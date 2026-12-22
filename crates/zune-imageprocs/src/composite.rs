//! Composite one image onto another with Porter-Duff operators and blend modes.
//!
//! See [`Composite`] and [`CompositeMethod`].
use crate::macro_utils::for_depth;
use crate::prelude::*;
use zune_core::bit_depth::BitType;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::planar_regions::PlanarRegionMut;
use zune_image::traits::{OperationColorValues, OperationsTrait};

use crate::traits::NumOps;
use crate::utils::calculate_gravity;
pub use crate::utils::Gravity;

/// Composite method to use when composing two images together.
///
/// Each variant corresponds to a Porter-Duff compositing operator or a blend mode.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CompositeMethod {
    /// Porter-Duff: place source over destination, blending via source alpha.
    ///
    /// Without alpha this copies the source, like [`Src`](Self::Src).
    Over,
    /// Porter-Duff: replace destination entirely with source.
    ///
    /// The destination is first cleared to opaque white (or max value), then the
    /// source is copied on top.
    Src,
    /// Porter-Duff: keep destination unchanged. A no-op.
    Dst,
    /// Porter-Duff: keep destination only where source is present (non-zero alpha).
    ///
    /// Requires an alpha channel. Uses the source alpha as a mask applied to the
    /// destination channels.
    DstIn,
    /// Porter-Duff: keep destination only where source is absent (zero alpha).
    ///
    /// Requires an alpha channel. Inverts the source alpha mask before applying it
    /// to the destination channels.
    DstOut,
    /// Porter-Duff: keep source only where destination has content (non-zero alpha).
    ///
    /// Requires an alpha channel.
    SrcIn,
    /// Porter-Duff: keep source only where destination has no content (zero alpha).
    ///
    /// Requires an alpha channel.
    SrcOut,
    /// Porter-Duff: show source and destination where they do not overlap; discard
    /// pixels that appear in both.
    ///
    /// Requires an alpha channel.
    Xor,
    /// Blend mode: multiply source and destination channel values together.
    ///
    /// The result is always darker than or equal to either input. Works on both
    /// alpha and non-alpha images; where the source is transparent the
    /// destination shows unchanged.
    Multiply,
    /// Blend mode: invert-multiply-invert (complement of Multiply).
    ///
    /// The result is always lighter than or equal to either input. Works on both
    /// alpha and non-alpha images; where the source is transparent the
    /// destination shows unchanged.
    Screen,
    /// Porter-Duff: clear the destination where the source lies, to
    /// transparent (or black without alpha).
    Clear,
    /// Porter-Duff: source on top of destination, only where the destination
    /// has content; the destination's alpha is kept.
    SrcAtop,
    /// Porter-Duff: destination over source, the reverse of [`Over`](Self::Over).
    DstOver,
    /// Porter-Duff: destination on top of source, only where the source has
    /// content; the source's alpha is used.
    DstAtop,
    /// Porter-Duff: add source and destination, clamping at full value.
    Add,
    /// Porter-Duff: add as much of the source as the destination has room
    /// (transparency) for.
    Saturate,
    /// Blend mode: [`Multiply`](Self::Multiply) or [`Screen`](Self::Screen)
    /// depending on the destination, keeping its highlights and shadows.
    Overlay,
    /// Blend mode: the darker of source and destination.
    Darken,
    /// Blend mode: the lighter of source and destination.
    Lighten,
    /// Blend mode: brighten the destination to reflect the source.
    ColorDodge,
    /// Blend mode: darken the destination to reflect the source.
    ColorBurn,
    /// Blend mode: [`Multiply`](Self::Multiply) or [`Screen`](Self::Screen)
    /// depending on the source, like a harsh spotlight.
    HardLight,
    /// Blend mode: darken or lighten depending on the source, like a diffused
    /// spotlight.
    SoftLight,
    /// Blend mode: the absolute difference of source and destination.
    Difference,
    /// Blend mode: like [`Difference`](Self::Difference) with lower contrast.
    Exclusion,
}

impl core::str::FromStr for CompositeMethod {
    type Err = ImageErrors;

    /// Parse ImageMagick's names, such as `over`, `dst-in` or `ColorDodge`
    fn from_str(name: &str) -> Result<CompositeMethod, ImageErrors> {
        Ok(match name.to_lowercase().replace(['-', '_'], "").as_str() {
            "over" | "srcover" => CompositeMethod::Over,
            "src" | "copy" | "replace" => CompositeMethod::Src,
            "dst" => CompositeMethod::Dst,
            "srcin" | "in" => CompositeMethod::SrcIn,
            "srcout" | "out" => CompositeMethod::SrcOut,
            "dstin" => CompositeMethod::DstIn,
            "dstout" => CompositeMethod::DstOut,
            "xor" => CompositeMethod::Xor,
            "multiply" => CompositeMethod::Multiply,
            "screen" => CompositeMethod::Screen,
            "clear" => CompositeMethod::Clear,
            "srcatop" | "atop" => CompositeMethod::SrcAtop,
            "dstover" => CompositeMethod::DstOver,
            "dstatop" => CompositeMethod::DstAtop,
            "plus" => CompositeMethod::Add,
            "overlay" => CompositeMethod::Overlay,
            "darken" => CompositeMethod::Darken,
            "lighten" => CompositeMethod::Lighten,
            "colordodge" => CompositeMethod::ColorDodge,
            "colorburn" => CompositeMethod::ColorBurn,
            "hardlight" => CompositeMethod::HardLight,
            "softlight" => CompositeMethod::SoftLight,
            "difference" => CompositeMethod::Difference,
            "exclusion" => CompositeMethod::Exclusion,
            _ => {
                return Err(ImageErrors::GenericString(format!(
                    "compose method `{name}` is not supported"
                )))
            }
        })
    }
}

impl CompositeMethod {
    /// Whether this is a separable blend mode, composited with the W3C
    /// formula: `B(Cd, Cs)` where both images have content, each image's own
    /// color where only one does
    const fn is_blend_mode(self) -> bool {
        matches!(
            self,
            CompositeMethod::Multiply
                | CompositeMethod::Screen
                | CompositeMethod::Overlay
                | CompositeMethod::Darken
                | CompositeMethod::Lighten
                | CompositeMethod::ColorDodge
                | CompositeMethod::ColorBurn
                | CompositeMethod::HardLight
                | CompositeMethod::SoftLight
                | CompositeMethod::Difference
                | CompositeMethod::Exclusion
        )
    }

    /// The operators that only mean something with an alpha channel, and do
    /// nothing without one
    const fn requires_alpha(self) -> bool {
        matches!(
            self,
            CompositeMethod::DstIn
                | CompositeMethod::DstOut
                | CompositeMethod::SrcIn
                | CompositeMethod::SrcOut
                | CompositeMethod::Xor
        )
    }

    /// The Porter-Duff factors `(Fa, Fb)` for source and destination, given
    /// their alphas: `out = Cs * As * Fa + Cd * Ad * Fb`
    fn porter_duff_factors(self, a_src: f32, a_dst: f32) -> (f32, f32) {
        match self {
            CompositeMethod::Over => (1.0, 1.0 - a_src),
            CompositeMethod::DstIn => (0.0, a_src),
            CompositeMethod::DstOut => (0.0, 1.0 - a_src),
            CompositeMethod::SrcIn => (a_dst, 0.0),
            CompositeMethod::SrcOut => (1.0 - a_dst, 0.0),
            CompositeMethod::Xor => (1.0 - a_dst, 1.0 - a_src),
            CompositeMethod::Clear => (0.0, 0.0),
            CompositeMethod::SrcAtop => (a_dst, 1.0 - a_src),
            CompositeMethod::DstOver => (1.0 - a_dst, 1.0),
            CompositeMethod::DstAtop => (1.0 - a_dst, a_src),
            CompositeMethod::Saturate => {
                let fa = if a_src > 0.0 { ((1.0 - a_dst) / a_src).min(1.0) } else { 1.0 };
                (fa, 1.0)
            }
            // Add; the other methods do not use these factors
            _ => (1.0, 1.0),
        }
    }
}

/// A separable blend function `B(Cd, Cs)` (destination, source), on values
/// from 0 to 1, as the W3C compositing specification defines them
fn blend_channel(method: CompositeMethod, cd: f32, cs: f32) -> f32 {
    let screen = |a: f32, b: f32| a + b - a * b;
    let hard_light = |cd: f32, cs: f32| {
        if cs <= 0.5 {
            cd * 2.0 * cs
        } else {
            screen(cd, 2.0 * cs - 1.0)
        }
    };
    match method {
        CompositeMethod::Multiply => cd * cs,
        CompositeMethod::Screen => screen(cd, cs),
        CompositeMethod::Overlay => hard_light(cs, cd),
        CompositeMethod::Darken => cd.min(cs),
        CompositeMethod::Lighten => cd.max(cs),
        CompositeMethod::ColorDodge => {
            if cd <= 0.0 {
                0.0
            } else if cs >= 1.0 {
                1.0
            } else {
                (cd / (1.0 - cs)).min(1.0)
            }
        }
        CompositeMethod::ColorBurn => {
            if cd >= 1.0 {
                1.0
            } else if cs <= 0.0 {
                0.0
            } else {
                1.0 - ((1.0 - cd) / cs).min(1.0)
            }
        }
        CompositeMethod::HardLight => hard_light(cd, cs),
        CompositeMethod::SoftLight => {
            if cs <= 0.5 {
                cd - (1.0 - 2.0 * cs) * cd * (1.0 - cd)
            } else {
                let d = if cd <= 0.25 {
                    ((16.0 * cd - 12.0) * cd + 4.0) * cd
                } else {
                    cd.sqrt()
                };
                cd + (2.0 * cs - 1.0) * (d - cd)
            }
        }
        CompositeMethod::Difference => (cd - cs).abs(),
        CompositeMethod::Exclusion => cd + cs - 2.0 * cd * cs,
        _ => cs,
    }
}

/// Composite one image onto another.
///
/// Animations are composited frame by frame: each destination frame gets the
/// source frame with the same index, and a source with fewer frames repeats
/// its last one, so a still image is drawn onto every frame.
///
/// The source is drawn onto the destination at a fixed position ([`Composite::new`])
/// or one given by a [`Gravity`] ([`Composite::new_gravity`]). Both images must share
/// the same depth and colorspace; the source may be any size and is clipped to the
/// destination.
///
/// There are two ways to run it:
/// - [`Composite::composite`] with the source borrowed, so it can be reused
///   (e.g. a watermark drawn onto many images).
/// - [`execute_multiple`](OperationsTrait::execute_multiple) on an image stack: the
///   top image is the source and is drawn onto the image below it.
///
/// # Example
/// ```
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_imageprocs::composite::{Composite, CompositeMethod, Gravity};
///
/// let logo = Image::fill(0_u8, ColorSpace::RGBA, 16, 16);
/// let op = Composite::new_gravity(CompositeMethod::Over, Gravity::BottomRight);
///
/// for _ in 0..3 {
///     let mut photo = Image::fill(255_u8, ColorSpace::RGBA, 64, 64);
///     op.composite(&logo, &mut photo).unwrap();
/// }
/// ```
#[allow(clippy::struct_field_names)]
pub struct Composite {
    geometry: Option<(usize, usize)>,
    composite_method: CompositeMethod,
    gravity: Option<Gravity>,
}

impl Composite {
    /// Create a new filter that will copy an image to a specific location specified by `position`
    /// using the composite method specified.
    ///
    /// The source image will be pulled from the top of the image stack during execution.
    #[must_use]
    pub fn new(composite_method: CompositeMethod, position: (usize, usize)) -> Composite {
        Composite {
            geometry: Some(position),
            composite_method,
            gravity: None,
        }
    }

    /// Create a new filter that will composite placing it in the location
    /// specified by gravity using the composite method specified.
    ///
    /// The source image will be pulled from the top of the image stack during execution.
    #[must_use]
    pub fn new_gravity(composite_method: CompositeMethod, gravity: Gravity) -> Composite {
        Composite {
            geometry: None,
            gravity: Some(gravity),
            composite_method,
        }
    }

    /// Draw `source` onto `destination` in place.
    ///
    /// `source` is only borrowed, so the same image can be composited onto many
    /// destinations without cloning it. `destination` keeps its size, and only its
    /// channels selected by its [channel mask](Image::channel_mask) change.
    ///
    /// # Errors
    /// Returns an error if the two images differ in depth or colorspace.
    pub fn composite(&self, source: &Image, destination: &mut Image) -> Result<(), ImageErrors> {
        if destination.depth() != source.depth() {
            return Err(ImageErrors::GenericStr(
                "Image depths do not match for composite",
            ));
        }

        if destination.colorspace() != source.colorspace() {
            return Err(ImageErrors::GenericString(format!(
                "Image colorspace does not match for composite src image = {:?}, dst_image = {:?}",
                source.colorspace(),
                destination.colorspace()
            )));
        }

        let (x, y) = match (self.gravity, self.geometry) {
            (Some(gravity), _) => calculate_gravity(source, destination, gravity),
            (None, Some(position)) => position,
            (None, None) => unreachable!("Composite is always built with a position or gravity"),
        };
        // blending reads every channel of both images; only the channels the
        // destination's mask selects keep the result
        destination.apply_with_channel_mask(|destination| {
            composite_two_images(source, destination, x, y, self.composite_method)
        })
    }
}

impl OperationsTrait for Composite {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // blending needs the colour and alpha of both images
        zune_image::traits::ChannelMaskSupport::Emulated
    }

    fn name(&self) -> &'static str {
        "Composite"
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Linear
    }
    fn execute_impl(&self, _image: &mut Image) -> Result<(), ImageErrors> {
        Err(ImageErrors::GenericStr(
            "Composite requires multiple images; it must be called via execute_multiple",
        ))
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }

    /// Executes the composite operation on the current image stack.
    ///
    /// It requires at least two images to be present in the pipeline's image queue.
    ///
    /// # Stack Manipulation
    /// **Note: This operation removes an item from the image stack.**
    ///
    /// The workflow is as follows:
    /// 1. **Pop:** The last (top) image is completely removed from the stack. This
    ///    becomes the `source` (overlay) image.
    /// 2. **Peek:** The next image in the stack (the new top) is accessed mutably.
    ///    This becomes the `destination` (background) image.
    /// 3. **Composite:** The `source` image is drawn onto the `destination` image
    ///    according to the configured geometry/gravity and composite method.
    ///
    /// As a result, the total number of images in the pipeline will decrease by one
    /// after this operation successfully executes.
    ///
    /// # Errors
    /// * Returns an error if the image stack contains fewer than 2 images.
    /// * Returns an error if the source and destination images have incompatible
    ///   bit depths or colorspaces.
    #[allow(clippy::too_many_lines)]
    fn execute_multiple(&self, images: &mut Vec<Image>) -> Result<(), ImageErrors> {
        if images.len() < 2 {
            return Err(ImageErrors::GenericStr(
                "Composite requires at least two images",
            ));
        }

        let src_image = images.pop().unwrap();
        let dst_image = images.last_mut().unwrap();
        self.composite(&src_image, dst_image)
    }
}

/// Draw each frame of the source onto the destination frame with the same
/// index. A source with fewer frames repeats its last one, so a still image
/// is drawn onto every frame of an animation; source frames past the
/// destination's are not used.
fn composite_two_images(
    src_image: &Image, dst_image: &mut Image, x: usize, y: usize, method: CompositeMethod,
) -> Result<(), ImageErrors> {
    let (src_width, src_height) = src_image.dimensions();
    let colorspace = dst_image.colorspace();
    let alpha_position = colorspace.alpha_position();

    macro_rules! composite_frames {
        ($t:ty) => {{
            // every channel of every source frame, read up front
            let src_frames = src_image
                .frames_ref()
                .iter()
                .map(|frame| {
                    frame
                        .channels_ref(colorspace, false)
                        .iter()
                        .map(|channel| channel.reinterpret_as::<$t>())
                        .collect::<Result<Vec<&[$t]>, _>>()
                })
                .collect::<Result<Vec<Vec<&[$t]>>, _>>()?;
            if src_frames.is_empty() {
                return Ok(());
            }
            let (width, height) = dst_image.dimensions();
            for (index, frame) in dst_image.frames_mut().iter_mut().enumerate() {
                let src_channels = &src_frames[index.min(src_frames.len() - 1)];
                Image::par_process_frame_regions::<$t, _>(
                    frame,
                    width,
                    height,
                    colorspace,
                    false,
                    |region| {
                        composite_region::<$t>(
                            region,
                            src_channels,
                            src_width,
                            src_height,
                            x,
                            y,
                            method,
                            alpha_position,
                        );
                    },
                )?;
            }
        }};
    }

    for_depth!(dst_image.depth().bit_type(), "composite", T => composite_frames!(T));
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn composite_region<T>(
    region: &mut PlanarRegionMut<'_, T>, src_channels: &[&[T]], src_width: usize,
    src_height: usize, start_x: usize, start_y: usize, method: CompositeMethod,
    alpha_idx: Option<usize>,
) where
    T: Copy + NumOps<T>,
    f32: From<T>,
{
    // 1. Calculate Y-axis intersection
    let r_start_y = region.y_offset;
    let r_end_y = region.y_offset + region.height;

    let overlap_start_y = r_start_y.max(start_y);
    let overlap_end_y = r_end_y.min(start_y + src_height);

    if overlap_start_y >= overlap_end_y {
        return;
    }

    // 2. Calculate X-axis intersection
    let overlap_start_x = start_x.min(region.width);
    let overlap_end_x = (start_x + src_width).min(region.width);
    let overlap_width = overlap_end_x.saturating_sub(overlap_start_x);

    if overlap_width == 0 {
        return;
    }

    // Determine channel indexes
    let color_channels = match alpha_idx {
        // ARGB
        Some(0) => 1..region.channels.len(),
        Some(last) => 0..last,
        None => 0..region.channels.len(),
    };

    let inv_max = 1.0 / f32::from(T::MAX_VAL);
    let max_val = f32::from(T::MAX_VAL);

    // Local macro to cleanly inline the spatial bounding box iteration
    // without triggering borrow checker conflicts or runtime branching.
    macro_rules! process_overlap {
        (|$s_idx:ident, $d_idx:ident| $body:block) => {
            for y in overlap_start_y..overlap_end_y {
                let src_y = y - start_y;
                let dst_local_y = y - r_start_y;

                let src_row_start = src_y * src_width;
                let dst_row_start = dst_local_y * region.width + overlap_start_x;

                for x in 0..overlap_width {
                    let $s_idx = src_row_start + x;
                    let $d_idx = dst_row_start + x;
                    $body
                }
            }
        };
    }

    // 3. Process the overlapping box based on the specified method
    match method {
        CompositeMethod::Dst => {
            // No-op: Destination remains entirely unchanged
        }
        CompositeMethod::Src => {
            process_overlap!(|s_idx, d_idx| {
                for c in 0..region.channels.len() {
                    region.channels[c][d_idx] = src_channels[c][s_idx];
                }
            });
        }
        CompositeMethod::Over
        | CompositeMethod::DstIn
        | CompositeMethod::DstOut
        | CompositeMethod::SrcIn
        | CompositeMethod::SrcOut
        | CompositeMethod::Xor
        | CompositeMethod::Multiply
        | CompositeMethod::Screen
        | CompositeMethod::Clear
        | CompositeMethod::SrcAtop
        | CompositeMethod::DstOver
        | CompositeMethod::DstAtop
        | CompositeMethod::Add
        | CompositeMethod::Saturate
        | CompositeMethod::Overlay
        | CompositeMethod::Darken
        | CompositeMethod::Lighten
        | CompositeMethod::ColorDodge
        | CompositeMethod::ColorBurn
        | CompositeMethod::HardLight
        | CompositeMethod::SoftLight
        | CompositeMethod::Difference
        | CompositeMethod::Exclusion => {
            // Colors are mixed premultiplied by their alpha, then divided by
            // the result's alpha. Without alpha both images count as opaque,
            // except for the operators that need alpha, which do nothing.
            if alpha_idx.is_none() && method.requires_alpha() {
                return;
            }
            let blend_mode = method.is_blend_mode();
            // integer samples round to the nearest value; float ones are kept
            let scale = |v: f32| {
                let v = v.clamp(0.0, 1.0) * max_val;
                if max_val > 1.0 { v.round() } else { v }
            };
            process_overlap!(|s_idx, d_idx| {
                let (a_src, a_dst) = match alpha_idx {
                    Some(a_idx) => (
                        (f32::from(src_channels[a_idx][s_idx]) * inv_max).clamp(0.0, 1.0),
                        (f32::from(region.channels[a_idx][d_idx]) * inv_max).clamp(0.0, 1.0),
                    ),
                    None => (1.0, 1.0),
                };
                let (fa, fb) = method.porter_duff_factors(a_src, a_dst);
                let out_alpha = if blend_mode {
                    a_src + a_dst - a_src * a_dst
                } else {
                    (a_src * fa + a_dst * fb).min(1.0)
                };
                for c in color_channels.clone() {
                    let c_src = (f32::from(src_channels[c][s_idx]) * inv_max).clamp(0.0, 1.0);
                    let c_dst = (f32::from(region.channels[c][d_idx]) * inv_max).clamp(0.0, 1.0);
                    let premultiplied = if blend_mode {
                        (1.0 - a_dst) * c_src * a_src
                            + (1.0 - a_src) * c_dst * a_dst
                            + a_src * a_dst * blend_channel(method, c_dst, c_src)
                    } else {
                        (c_src * a_src * fa + c_dst * a_dst * fb).min(1.0)
                    };
                    let out = if out_alpha > 0.0 { premultiplied / out_alpha } else { 0.0 };
                    region.channels[c][d_idx] = T::from_f32(scale(out));
                }
                if let Some(a_idx) = alpha_idx {
                    region.channels[a_idx][d_idx] = T::from_f32(scale(out_alpha));
                }
            });
        }
    }
}
// ─── Tests ────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use crate::prelude::*;
    use zune_core::colorspace::ColorSpace;
    use zune_image::image::Image;
    use zune_image::traits::OperationsTrait;

    use crate::composite::{Composite, CompositeMethod};

    // ── helpers ──────────────────────────────────────────────────────────────

    fn rgba_pixel(r: u8, g: u8, b: u8, a: u8) -> Image {
        Image::from_fn(1usize, 1usize, ColorSpace::RGBA, |_y, _x, pixels| {
            pixels[0] = r;
            pixels[1] = g;
            pixels[2] = b;
            pixels[3] = a;
        })
    }

    fn rgb_pixel(r: u8, g: u8, b: u8) -> Image {
        Image::from_fn(1usize, 1usize, ColorSpace::RGB, |_y, _x, pixels| {
            pixels[0] = r;
            pixels[1] = g;
            pixels[2] = b;
        })
    }

    /// Read a single channel value from the first pixel of an image.
    fn pixel_channel(images: &[Image], channel: usize) -> u8 {
        images[0].channels_ref(false)[channel].as_bytes()[0]
    }

    // ── Over (alpha-aware) ────────────────────────────────────────────────────

    /// Fully opaque source completely replaces the destination.
    #[test]
    fn over_opaque_src_replaces_dst() {
        let dst = rgba_pixel(0x00, 0x00, 0x00, 0xff);
        let src = rgba_pixel(0xff, 0x00, 0x00, 0xff);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::Over, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(
            pixel_channel(&images, 0),
            0xff,
            "red channel should be 0xff"
        );
    }

    /// Fully transparent source leaves the destination unchanged.
    #[test]
    fn over_transparent_src_leaves_dst() {
        let dst = rgba_pixel(0x80, 0x80, 0x80, 0xff);
        let src = rgba_pixel(0xff, 0x00, 0x00, 0x00); // transparent red
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::Over, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        // Destination should be essentially unchanged
        assert_eq!(
            pixel_channel(&images, 0),
            0x80,
            "red channel should stay 0x80"
        );
        assert_eq!(
            pixel_channel(&images, 1),
            0x80,
            "green channel should stay 0x80"
        );
    }

    /// Alpha channel follows the Porter-Duff Over formula:
    /// α_o = α_src + α_dst · (1 − α_src).
    #[test]
    fn over_alpha_channel_formula() {
        // opaque src over transparent dst → fully opaque result
        let dst = rgba_pixel(0, 0, 0, 0x00);
        let src = rgba_pixel(0, 0, 0, 0xff);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::Over, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 3), 0xff);
    }

    // ── Src ───────────────────────────────────────────────────────────────────

    /// Src clears the destination and copies the source.
    #[test]
    fn src_overwrites_dst() {
        let dst = rgba_pixel(0x80, 0x80, 0x80, 0xff);
        let src = rgba_pixel(0x42, 0x00, 0x00, 0xff);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::Src, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 0), 0x42);
    }

    // ── Dst ───────────────────────────────────────────────────────────────────

    /// Dst is a no-op; destination must be unchanged.
    #[test]
    fn dst_leaves_destination_unchanged() {
        let dst = rgba_pixel(0xAB, 0xCD, 0xEF, 0xff);
        let src = rgba_pixel(0x01, 0x02, 0x03, 0xff);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::Dst, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 0), 0xAB);
        assert_eq!(pixel_channel(&images, 1), 0xCD);
        assert_eq!(pixel_channel(&images, 2), 0xEF);
    }

    // ── DstIn ─────────────────────────────────────────────────────────────────

    /// DstIn with fully opaque source leaves destination channels unchanged.
    #[test]
    fn dst_in_opaque_src_preserves_dst() {
        let dst = rgba_pixel(0x80, 0x40, 0x20, 0xff);
        let src = rgba_pixel(0x00, 0x00, 0x00, 0xff); // fully opaque mask
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::DstIn, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 0), 0x80);
    }

    /// DstIn with fully transparent source zeros the destination channels.
    #[test]
    fn dst_in_transparent_src_clears_dst() {
        let dst = rgba_pixel(0x80, 0x80, 0x80, 0xff);
        let src = rgba_pixel(0x00, 0x00, 0x00, 0x00); // fully transparent
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::DstIn, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 0), 0x00);
        assert_eq!(
            pixel_channel(&images, 3),
            0x00,
            "alpha should also be zeroed"
        );
    }

    // ── DstOut ────────────────────────────────────────────────────────────────

    /// DstOut with fully transparent source leaves destination unchanged.
    #[test]
    fn dst_out_transparent_src_keeps_dst() {
        let dst = rgba_pixel(0x80, 0x80, 0x80, 0xff);
        let src = rgba_pixel(0x00, 0x00, 0x00, 0x00);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::DstOut, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 0), 0x80);
    }

    /// DstOut with fully opaque source clears the destination.
    #[test]
    fn dst_out_opaque_src_clears_dst() {
        let dst = rgba_pixel(0x80, 0x80, 0x80, 0xff);
        let src = rgba_pixel(0x00, 0x00, 0x00, 0xff);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::DstOut, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 0), 0x00);
        assert_eq!(pixel_channel(&images, 3), 0x00);
    }

    // ── SrcIn ─────────────────────────────────────────────────────────────────

    /// SrcIn with fully opaque destination lets source through unchanged.
    #[test]
    fn src_in_opaque_dst_passes_src() {
        let dst = rgba_pixel(0x00, 0x00, 0x00, 0xff);
        let src = rgba_pixel(0xCC, 0x00, 0x00, 0xff);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::SrcIn, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 0), 0xCC);
    }

    /// SrcIn with fully transparent destination zeros the output.
    #[test]
    fn src_in_transparent_dst_clears_output() {
        let dst = rgba_pixel(0x00, 0x00, 0x00, 0x00);
        let src = rgba_pixel(0xCC, 0x00, 0x00, 0xff);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::SrcIn, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 0), 0x00);
        assert_eq!(pixel_channel(&images, 3), 0x00);
    }

    // ── SrcOut ────────────────────────────────────────────────────────────────

    /// SrcOut with fully transparent destination passes source through.
    #[test]
    fn src_out_transparent_dst_passes_src() {
        let dst = rgba_pixel(0x00, 0x00, 0x00, 0x00);
        let src = rgba_pixel(0xCC, 0x00, 0x00, 0xff);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::SrcOut, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 0), 0xCC);
    }

    /// SrcOut with fully opaque destination clears the output.
    #[test]
    fn src_out_opaque_dst_clears_output() {
        let dst = rgba_pixel(0x00, 0x00, 0x00, 0xff);
        let src = rgba_pixel(0xCC, 0x00, 0x00, 0xff);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::SrcOut, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 0), 0x00);
        assert_eq!(pixel_channel(&images, 3), 0x00);
    }

    // ── Xor ───────────────────────────────────────────────────────────────────

    /// Xor of identical images should produce a fully transparent result.
    #[test]
    fn xor_identical_images_cancels() {
        let img_a = rgba_pixel(0x80, 0x80, 0x80, 0xff);
        let img_b = rgba_pixel(0x80, 0x80, 0x80, 0xff);
        let mut images = vec![img_a, img_b];
        Composite::new(CompositeMethod::Xor, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(
            pixel_channel(&images, 3),
            0x00,
            "α should be 0 for Xor of identical opaque images"
        );
    }

    /// Xor of src-transparent dst preserves only the source shape.
    #[test]
    fn xor_transparent_dst_keeps_src() {
        let dst = rgba_pixel(0x00, 0x00, 0x00, 0x00);
        let src = rgba_pixel(0xCC, 0x00, 0x00, 0xff);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::Xor, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 0), 0xCC);
        assert_eq!(pixel_channel(&images, 3), 0xff);
    }

    // ── Multiply ─────────────────────────────────────────────────────────────

    /// Multiplying by full white (0xff) should leave the destination unchanged.
    #[test]
    fn multiply_by_white_is_identity() {
        let dst = rgb_pixel(0x80, 0x40, 0x20);
        let src = rgb_pixel(0xff, 0xff, 0xff);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::Multiply, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 0), 0x80);
        assert_eq!(pixel_channel(&images, 1), 0x40);
        assert_eq!(pixel_channel(&images, 2), 0x20);
    }

    /// Multiplying by black (0x00) should produce black.
    #[test]
    fn multiply_by_black_gives_black() {
        let dst = rgb_pixel(0xff, 0xff, 0xff);
        let src = rgb_pixel(0x00, 0x00, 0x00);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::Multiply, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 0), 0x00);
        assert_eq!(pixel_channel(&images, 1), 0x00);
        assert_eq!(pixel_channel(&images, 2), 0x00);
    }

    /// Multiply result is always ≤ both inputs (darkening).
    #[test]
    fn multiply_is_darkening() {
        let dst = rgb_pixel(0xC0, 0x80, 0x40);
        let src = rgb_pixel(0x80, 0xC0, 0x80);
        let src_r = 0xC0_u8;
        let dst_r = 0x80_u8;
        let expected_r =
            ((f32::from(src_r) / 255.0) * (f32::from(dst_r) / 255.0) * 255.0).round() as u8;

        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::Multiply, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        let result_r = pixel_channel(&images, 0);
        assert!(
            result_r <= src_r && result_r <= dst_r,
            "Multiply should be ≤ both inputs; got {result_r}"
        );
        assert!(
            (i16::from(result_r) - i16::from(expected_r)).abs() <= 1,
            "Expected ~{expected_r}, got {result_r}"
        );
    }

    // ── Screen ────────────────────────────────────────────────────────────────

    /// Screen with black source is identity.
    #[test]
    fn screen_by_black_is_identity() {
        let dst = rgb_pixel(0x80, 0x40, 0x20);
        let src = rgb_pixel(0x00, 0x00, 0x00);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::Screen, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 0), 0x80);
        assert_eq!(pixel_channel(&images, 1), 0x40);
        assert_eq!(pixel_channel(&images, 2), 0x20);
    }

    /// Screen with white produces white.
    #[test]
    fn screen_by_white_gives_white() {
        let dst = rgb_pixel(0x40, 0x80, 0xC0);
        let src = rgb_pixel(0xff, 0xff, 0xff);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::Screen, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        assert_eq!(pixel_channel(&images, 0), 0xff);
        assert_eq!(pixel_channel(&images, 1), 0xff);
        assert_eq!(pixel_channel(&images, 2), 0xff);
    }

    /// Screen result is always ≥ both inputs (brightening).
    #[test]
    fn screen_is_brightening() {
        let src_r = 0xC0_u8;
        let dst_r = 0x80_u8;
        let expected_r = (255.0
            - (1.0 - f32::from(src_r) / 255.0) * (1.0 - f32::from(dst_r) / 255.0) * 255.0)
            .round() as u8;

        let dst = rgb_pixel(dst_r, 0x80, 0x40);
        let src = rgb_pixel(src_r, 0xC0, 0x80);
        let mut images = vec![dst, src];
        Composite::new(CompositeMethod::Screen, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        let result_r = pixel_channel(&images, 0);
        assert!(
            result_r >= src_r && result_r >= dst_r,
            "Screen should be ≥ both inputs; got {result_r}"
        );
        assert!(
            (i16::from(result_r) - i16::from(expected_r)).abs() <= 1,
            "Expected ~{expected_r}, got {result_r}"
        );
    }

    // ── Porter-Duff operators and blend modes added for sharp's set ──────────

    /// Composite `src` onto `dst` and return the destination's first pixel.
    fn run(method: CompositeMethod, dst: Image, src: Image) -> Vec<u8> {
        let channels = dst.colorspace().num_components();
        let mut images = vec![dst, src];
        Composite::new(method, (0, 0))
            .execute_multiple(&mut images)
            .unwrap();
        (0..channels).map(|c| pixel_channel(&images, c)).collect()
    }

    #[test]
    fn clear_makes_transparent_black() {
        let out = run(CompositeMethod::Clear, rgba_pixel(10, 20, 30, 255), rgba_pixel(1, 2, 3, 255));
        assert_eq!(out, [0, 0, 0, 0]);
    }

    #[test]
    fn dst_over_keeps_an_opaque_destination() {
        let out = run(CompositeMethod::DstOver, rgba_pixel(255, 0, 0, 255), rgba_pixel(0, 0, 255, 255));
        assert_eq!(out, [255, 0, 0, 255]);
    }

    #[test]
    fn dst_over_shows_the_source_through_a_transparent_destination() {
        let out = run(CompositeMethod::DstOver, rgba_pixel(0, 0, 0, 0), rgba_pixel(0, 0, 255, 255));
        assert_eq!(out, [0, 0, 255, 255]);
    }

    /// Colors are divided by the result's alpha: half-transparent red over
    /// blue is half red, half blue, not a darkened mix.
    #[test]
    fn dst_over_with_half_alpha() {
        let out = run(CompositeMethod::DstOver, rgba_pixel(255, 0, 0, 128), rgba_pixel(0, 0, 255, 255));
        assert_eq!(out, [128, 0, 127, 255]);
    }

    #[test]
    fn src_atop_keeps_the_destination_alpha() {
        let out = run(CompositeMethod::SrcAtop, rgba_pixel(255, 0, 0, 255), rgba_pixel(0, 0, 255, 255));
        assert_eq!(out, [0, 0, 255, 255]);
        let out = run(CompositeMethod::SrcAtop, rgba_pixel(255, 0, 0, 0), rgba_pixel(0, 0, 255, 255));
        assert_eq!(out[3], 0);
    }

    #[test]
    fn dst_atop_uses_the_source_alpha() {
        let out = run(CompositeMethod::DstAtop, rgba_pixel(255, 0, 0, 255), rgba_pixel(0, 0, 255, 255));
        assert_eq!(out, [255, 0, 0, 255]);
        let out = run(CompositeMethod::DstAtop, rgba_pixel(255, 0, 0, 255), rgba_pixel(0, 0, 255, 0));
        assert_eq!(out[3], 0);
    }

    #[test]
    fn add_clamps() {
        assert_eq!(run(CompositeMethod::Add, rgb_pixel(100, 200, 0), rgb_pixel(100, 100, 0)), [200, 255, 0]);
    }

    #[test]
    fn saturate_fills_the_transparency_left() {
        let out = run(CompositeMethod::Saturate, rgba_pixel(0, 0, 0, 128), rgba_pixel(255, 255, 255, 255));
        assert_eq!(out, [127, 127, 127, 255]);
    }

    #[test]
    fn separable_blend_modes() {
        let blend = |method, d: u8, s: u8| run(method, rgb_pixel(d, d, d), rgb_pixel(s, s, s))[0];
        assert_eq!(blend(CompositeMethod::Darken, 100, 200), 100);
        assert_eq!(blend(CompositeMethod::Lighten, 100, 200), 200);
        assert_eq!(blend(CompositeMethod::Difference, 200, 50), 150);
        // 128/255 on both sides: 127.498
        assert_eq!(blend(CompositeMethod::Exclusion, 128, 128), 127);
        // destination 0.2 is in the shadows: multiply by twice it
        assert_eq!(blend(CompositeMethod::Overlay, 51, 204), 82);
        assert_eq!(blend(CompositeMethod::HardLight, 64, 191), 159);
        assert_eq!(blend(CompositeMethod::SoftLight, 64, 255), 128);
        assert_eq!(blend(CompositeMethod::ColorDodge, 64, 128), 129);
        assert_eq!(blend(CompositeMethod::ColorBurn, 192, 128), 129);
        assert_eq!(blend(CompositeMethod::ColorDodge, 0, 255), 0);
        assert_eq!(blend(CompositeMethod::ColorBurn, 255, 0), 255);
    }

    /// A transparent source leaves the destination as it was.
    #[test]
    fn blend_modes_respect_source_alpha() {
        for method in [
            CompositeMethod::Overlay,
            CompositeMethod::Darken,
            CompositeMethod::Lighten,
            CompositeMethod::ColorDodge,
            CompositeMethod::ColorBurn,
            CompositeMethod::HardLight,
            CompositeMethod::SoftLight,
            CompositeMethod::Difference,
            CompositeMethod::Exclusion,
        ] {
            let out = run(method, rgba_pixel(100, 150, 200, 255), rgba_pixel(255, 0, 0, 0));
            assert_eq!(out, [100, 150, 200, 255], "{method:?}");
        }
    }

    /// 16-bit and float images go through the same arithmetic.
    #[test]
    fn blend_modes_on_other_depths() {
        let mut dst = Image::fill(0.5_f32, ColorSpace::RGB, 1, 1);
        let src = Image::fill(0.25_f32, ColorSpace::RGB, 1, 1);
        Composite::new(CompositeMethod::Difference, (0, 0))
            .composite(&src, &mut dst)
            .unwrap();
        let v = dst.channels_ref(false)[0].reinterpret_as::<f32>().unwrap()[0];
        assert!((v - 0.25).abs() < 1e-6);

        let mut dst = Image::fill(40_000_u16, ColorSpace::RGB, 1, 1);
        let src = Image::fill(30_000_u16, ColorSpace::RGB, 1, 1);
        Composite::new(CompositeMethod::Add, (0, 0))
            .composite(&src, &mut dst)
            .unwrap();
        assert_eq!(dst.channels_ref(false)[0].reinterpret_as::<u16>().unwrap()[0], u16::MAX);
    }

    // ── Alpha and depth handling of the original operators ───────────────────

    /// A half-transparent source mask keeps the destination's color and
    /// halves its alpha, rather than darkening the color.
    #[test]
    fn dst_in_keeps_color_at_half_alpha() {
        let out = run(CompositeMethod::DstIn, rgba_pixel(255, 0, 0, 255), rgba_pixel(0, 0, 0, 128));
        assert_eq!(out, [255, 0, 0, 128]);
    }

    #[test]
    fn src_in_keeps_color_at_half_alpha() {
        let out = run(CompositeMethod::SrcIn, rgba_pixel(0, 0, 0, 128), rgba_pixel(0, 255, 0, 255));
        assert_eq!(out, [0, 255, 0, 128]);
    }

    #[test]
    fn dst_out_and_src_out_keep_color() {
        let out = run(CompositeMethod::DstOut, rgba_pixel(255, 0, 0, 255), rgba_pixel(0, 0, 0, 128));
        assert_eq!(out, [255, 0, 0, 127]);
        let out = run(CompositeMethod::SrcOut, rgba_pixel(0, 0, 0, 128), rgba_pixel(0, 0, 255, 255));
        assert_eq!(out, [0, 0, 255, 127]);
    }

    #[test]
    fn xor_keeps_color_where_one_image_shows() {
        let out = run(CompositeMethod::Xor, rgba_pixel(0, 0, 0, 0), rgba_pixel(0, 0, 255, 128));
        assert_eq!(out, [0, 0, 255, 128]);
    }

    /// Over a half-transparent destination, the colors mix by the share each
    /// contributes to the result.
    #[test]
    fn over_half_transparent_destination() {
        let out = run(CompositeMethod::Over, rgba_pixel(255, 0, 0, 128), rgba_pixel(0, 0, 255, 128));
        // alpha 0.752 (128/255 is a little over half): blue 0.502 of it, red the rest
        assert_eq!(out, [85, 0, 170, 192]);
    }

    /// A transparent source no longer changes the destination.
    #[test]
    fn multiply_and_screen_respect_source_alpha() {
        for method in [CompositeMethod::Multiply, CompositeMethod::Screen] {
            let out = run(method, rgba_pixel(100, 150, 200, 255), rgba_pixel(0, 255, 0, 0));
            assert_eq!(out, [100, 150, 200, 255], "{method:?}");
        }
    }

    /// The masking operators still need alpha: without it they do nothing.
    #[test]
    fn masking_operators_without_alpha_do_nothing() {
        for method in [
            CompositeMethod::DstIn,
            CompositeMethod::DstOut,
            CompositeMethod::SrcIn,
            CompositeMethod::SrcOut,
            CompositeMethod::Xor,
        ] {
            assert_eq!(run(method, rgb_pixel(10, 20, 30), rgb_pixel(200, 100, 0)), [10, 20, 30], "{method:?}");
        }
    }

    /// Alpha is the first channel in ARGB and the last in the others
    #[test]
    fn alpha_can_be_first_or_last() {
        let pixel = |[r, g, b, a]: [u8; 4], colorspace| {
            let mut image = rgba_pixel(r, g, b, a);
            image.convert_color(colorspace).unwrap();
            image
        };
        for method in [
            CompositeMethod::Over,
            CompositeMethod::Src,
            CompositeMethod::DstIn,
            CompositeMethod::SrcOut,
            CompositeMethod::Xor,
            CompositeMethod::Multiply,
        ] {
            let result = |colorspace| {
                let dst = pixel([250, 120, 10, 200], colorspace);
                let src = pixel([20, 90, 240, 100], colorspace);
                let mut images = vec![dst, src];
                Composite::new(method, (0, 0)).execute_multiple(&mut images).unwrap();
                images[0].convert_color(ColorSpace::RGBA).unwrap();
                images[0].flatten_to_u8()
            };
            let expected = result(ColorSpace::RGBA);
            assert_eq!(result(ColorSpace::ARGB), expected, "{method:?}");
            assert_eq!(result(ColorSpace::BGRA), expected, "{method:?}");
        }
    }

    /// Float images keep fractional results instead of snapping to 0 or 1.
    #[test]
    fn float_results_are_not_rounded() {
        let mut dst = Image::fill(0.5_f32, ColorSpace::RGB, 1, 1);
        let src = Image::fill(0.5_f32, ColorSpace::RGB, 1, 1);
        Composite::new(CompositeMethod::Multiply, (0, 0))
            .composite(&src, &mut dst)
            .unwrap();
        let v = dst.channels_ref(false)[0].reinterpret_as::<f32>().unwrap()[0];
        assert!((v - 0.25).abs() < 1e-6, "{v}");

        let mut dst = Image::fill(0.2_f32, ColorSpace::RGBA, 1, 1);
        let src = Image::fill(0.6_f32, ColorSpace::RGBA, 1, 1);
        Composite::new(CompositeMethod::Over, (0, 0))
            .composite(&src, &mut dst)
            .unwrap();
        let alpha = dst.channels_ref(false)[3].reinterpret_as::<f32>().unwrap()[0];
        assert!((alpha - (0.6 + 0.2 * 0.4)).abs() < 1e-6, "{alpha}");
    }

    // ── Animations ────────────────────────────────────────────────────────────

    /// An RGB animation of 2x2 frames, each one gray `level`.
    fn animation(levels: &[u8]) -> Image {
        use zune_core::bit_depth::BitDepth;
        let frames = levels
            .iter()
            .map(|&v| Image::fill(v, ColorSpace::RGB, 2, 2).frames_ref()[0].clone())
            .collect();
        Image::new_frames(frames, BitDepth::Eight, 2, 2, ColorSpace::RGB)
    }

    /// The first sample of each frame
    fn frame_levels(image: &Image) -> Vec<u8> {
        image
            .frames_ref()
            .iter()
            .map(|f| f.channels_ref(ColorSpace::RGB, false)[0].reinterpret_as::<u8>().unwrap()[0])
            .collect()
    }

    #[test]
    fn each_frame_gets_the_matching_source_frame() {
        let mut dst = animation(&[0, 0, 0]);
        Composite::new(CompositeMethod::Src, (0, 0))
            .composite(&animation(&[10, 20, 30]), &mut dst)
            .unwrap();
        assert_eq!(frame_levels(&dst), [10, 20, 30]);
    }

    #[test]
    fn a_still_source_goes_on_every_frame() {
        let mut dst = animation(&[100, 150, 200]);
        Composite::new(CompositeMethod::Add, (0, 0))
            .composite(&animation(&[10]), &mut dst)
            .unwrap();
        assert_eq!(frame_levels(&dst), [110, 160, 210]);
    }

    /// A shorter source repeats its last frame; a longer one is cut short.
    #[test]
    fn source_and_destination_frame_counts_differ() {
        let mut dst = animation(&[0, 0, 0, 0]);
        Composite::new(CompositeMethod::Src, (0, 0))
            .composite(&animation(&[10, 20]), &mut dst)
            .unwrap();
        assert_eq!(frame_levels(&dst), [10, 20, 20, 20]);

        let mut dst = animation(&[0, 0]);
        Composite::new(CompositeMethod::Src, (0, 0))
            .composite(&animation(&[10, 20, 30]), &mut dst)
            .unwrap();
        assert_eq!(frame_levels(&dst), [10, 20]);
    }

    // ── Error paths ───────────────────────────────────────────────────────────

    /// Attempting to composite with fewer than two images is an error.
    #[test]
    fn error_on_single_image() {
        let img = rgba_pixel(0, 0, 0, 255);
        let mut images = vec![img];
        let result = Composite::new(CompositeMethod::Over, (0, 0)).execute_multiple(&mut images);
        assert!(result.is_err());
    }

    /// Mismatched bit depths must return an error.
    #[test]
    fn error_on_depth_mismatch() {
        use zune_image::image::Image;
        let dst = Image::from_fn(1usize, 1usize, ColorSpace::RGB, |_, _, p: &mut [u8; 4]| {
            p[0] = 0;
            p[1] = 0;
            p[2] = 0;
        });
        let src = Image::from_fn(1usize, 1usize, ColorSpace::RGB, |_, _, p: &mut [u16; 4]| {
            p[0] = 0;
            p[1] = 0;
            p[2] = 0;
        });
        let mut images = vec![dst, src];
        let result = Composite::new(CompositeMethod::Over, (0, 0)).execute_multiple(&mut images);
        assert!(result.is_err());
    }
}
