//! Affine transformations (rotate, scale, shear, translate) with bilinear interpolation.
//!
//! See [`AffineTransform`]. The transform runs in linear light and premultiplies alpha
//! when needed, and the canvas grows to fit the transformed image.
use crate::prelude::*;
use core::cmp::Ordering;

use crate::premul_alpha::PremultiplyAlpha;
use crate::utils::rgba_to_channels;
use crate::transfer_curve::{ConversionType, TransferCurve, TransferFunction};
use zune_core::bit_depth::{BitDepth, BitType};
use zune_core::colorspace::ColorCharacteristics;
use zune_core::log::{trace, warn};
use zune_image::channel::Channel;
use zune_image::frame::Frame;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::metadata::AlphaState;
use zune_image::traits::{OperationColorValues, OperationsTrait};

// -----------------------------------------------------------------------------
// Exact Integer Math Helpers for Scanline Intersection
// -----------------------------------------------------------------------------
#[inline(always)]
fn div_floor(a: i64, b: i64) -> i64 {
    let res = a / b;
    let rem = a % b;
    if rem != 0 && ((a < 0) != (b < 0)) {
        res - 1
    } else {
        res
    }
}

#[inline(always)]
fn div_ceil(a: i64, b: i64) -> i64 {
    let res = a / b;
    let rem = a % b;
    if rem != 0 && ((a < 0) == (b < 0)) {
        res + 1
    } else {
        res
    }
}

#[inline(always)]
fn update_exact_bounds(v: i64, base: i64, max_val: i64, t_min: &mut i64, t_max: &mut i64) {
    match v.cmp(&0) {
        Ordering::Less => {
            let t1 = div_floor(-base, v);
            let t2 = div_ceil(max_val - base, v);
            *t_min = (*t_min).max(t2);
            *t_max = (*t_max).min(t1);
        }
        Ordering::Equal => {
            if base < 0 || base > max_val {
                *t_max = -1; // invalid
            }
        }
        Ordering::Greater => {
            let t1 = div_ceil(-base, v);
            let t2 = div_floor(max_val - base, v);
            *t_min = (*t_min).max(t1);
            *t_max = (*t_max).min(t2);
        }
    }
}

/// Affine transformation matrix in the form:
/// | a  b  tx |
/// | c  d  ty |
/// | 0  0  1  |
#[derive(Debug, Clone, Copy)]
pub struct AffineTransform {
    /// Row 0, column 0: x scale / rotation component
    pub a: f32,
    /// Row 0, column 1: contribution of input `y` to output `x` (shear / rotation)
    pub b: f32,
    /// Row 1, column 0: contribution of input `x` to output `y` (shear / rotation)
    pub c: f32,
    /// Row 1, column 1: y scale / rotation component
    pub d: f32,
    /// Translation along x, in pixels
    pub tx: f32,
    /// Translation along y, in pixels
    pub ty: f32,
}

impl AffineTransform {
    /// Create a transform from its six matrix coefficients
    /// (see the struct docs for their layout).
    #[must_use]
    pub fn new(a: f32, b: f32, c: f32, d: f32, tx: f32, ty: f32) -> Self {
        Self { a, b, c, d, tx, ty }
    }
    /// The identity transform, which leaves every point where it is.
    #[must_use]
    pub fn identity() -> Self {
        Self::new(1.0, 0.0, 0.0, 1.0, 0.0, 0.0)
    }

    /// A rotation about the origin by `angle` **degrees**.
    ///
    /// With image coordinates (y pointing down), a positive angle turns the image clockwise.
    #[must_use]
    pub fn rotation(angle: f32) -> Self {
        let rad = angle.to_radians();
        let cos = rad.cos();
        let sin = rad.sin();
        Self::new(cos, -sin, sin, cos, 0.0, 0.0)
    }

    /// A translation by `tx` pixels along x and `ty` pixels along y.
    #[must_use]
    pub fn translation(tx: f32, ty: f32) -> Self {
        Self::new(1.0, 0.0, 0.0, 1.0, tx, ty)
    }

    /// A scale by `sx` along x and `sy` along y (`1.0` keeps the size).
    #[must_use]
    pub fn scale(sx: f32, sy: f32) -> Self {
        Self::new(sx, 0.0, 0.0, sy, 0.0, 0.0)
    }

    /// A shear: output `x` gains `shx * y`, and output `y` gains `shy * x`.
    #[must_use]
    pub fn shear(shx: f32, shy: f32) -> Self {
        Self::new(1.0, shx, shy, 1.0, 0.0, 0.0)
    }

    /// Compose two transforms, returning the matrix product `self × other`.
    ///
    /// **Note the order:** the result applies `other` first and `self` second,
    /// i.e. `a.then(&b).transform_point(p) == a.transform_point(b.transform_point(p))`.
    ///
    /// ```
    /// use zune_imageprocs::affine::AffineTransform;
    ///
    /// let translate = AffineTransform::translation(10.0, 0.0);
    /// let scale = AffineTransform::scale(2.0, 1.0);
    /// // scale first, then translate: 0 * 2 + 10
    /// let (x, _) = translate.then(&scale).transform_point(0.0, 0.0);
    /// assert!((x - 10.0).abs() < 1e-5);
    /// ```
    #[must_use]
    pub fn then(&self, other: &AffineTransform) -> Self {
        Self {
            a: self.a * other.a + self.b * other.c,
            b: self.a * other.b + self.b * other.d,
            c: self.c * other.a + self.d * other.c,
            d: self.c * other.b + self.d * other.d,
            tx: self.a * other.tx + self.b * other.ty + self.tx,
            ty: self.c * other.tx + self.d * other.ty + self.ty,
        }
    }

    /// Map the point `(x, y)` through this transform.
    #[must_use]
    pub fn transform_point(&self, x: f32, y: f32) -> (f32, f32) {
        (
            self.a * x + self.b * y + self.tx,
            self.c * x + self.d * y + self.ty,
        )
    }

    /// The inverse transform, or `None` if the matrix is singular
    /// (its determinant is within `f32::EPSILON` of zero).
    #[must_use]
    pub fn inverse(&self) -> Option<Self> {
        let det = self.a * self.d - self.b * self.c;
        if det.abs() < f32::EPSILON {
            return None;
        }
        let inv_det = 1.0 / det;
        Some(Self {
            a: self.d * inv_det,
            b: -self.b * inv_det,
            c: -self.c * inv_det,
            d: self.a * inv_det,
            tx: (self.b * self.ty - self.d * self.tx) * inv_det,
            ty: (self.c * self.tx - self.a * self.ty) * inv_det,
        })
    }

    /// Apply the transform, filling the area outside the transformed image with
    /// `background`, a normalized (`0.0..=1.0`) value used for every channel,
    /// alpha included.
    pub(crate) fn execute_with_background(
        &self, image: &mut Image, background: f32,
    ) -> Result<(), ImageErrors> {
        let n = image.colorspace().num_components();
        self.execute_with_background_channels(image, &vec![background; n])
    }

    /// Apply the transform, filling the area outside the transformed image with
    /// `background`, one normalized (`0.0..=1.0`) value per channel of the image,
    /// in the order of its colorspace, alpha included.
    pub(crate) fn execute_with_background_channels(
        &self, image: &mut Image, background: &[f32],
    ) -> Result<(), ImageErrors> {
        self.transform_image(image, background, false)
    }

    /// Apply the transform onto a canvas that fits the result, or with `keep_size`
    /// onto one of the image's own size and place, as ImageMagick's `-distort` does
    #[allow(clippy::too_many_lines)]
    fn transform_image(
        &self, image: &mut Image, background: &[f32], keep_size: bool,
    ) -> Result<(), ImageErrors> {
        if self.inverse().is_none() {
            warn!(
                "a={},b={},c={},d={},tx={},ty={}",
                self.a, self.b, self.c, self.d, self.tx, self.ty
            );
            return Err(ImageErrors::GenericString(
                "AffineTransform doesn't have inverse".to_string(),
            ));
        }

        let is_image_linear = image.metadata().color_trc() == Some(ColorCharacteristics::Linear);
        let transfer_function = TransferFunction::from(
            image
                .metadata()
                .color_trc()
                .unwrap_or(ColorCharacteristics::sRGB),
        );

        let original_depth = image.depth();
        let is_premultiplied = image.metadata().is_premultiplied_alpha();
        let colorspace = image.colorspace();
        let alpha_position = colorspace.alpha_position();
        let needs_premultiply = !is_premultiplied && alpha_position.is_some();

        if needs_premultiply || (!is_image_linear && original_depth == BitDepth::Sixteen) {
            // Convert before linearizing so the transfer curve runs at full precision;
            // linear light stored back in 16 bits loses several levels in dark tones
            image.convert_depth(BitDepth::Float32)?;
        } else if !is_image_linear && original_depth == BitDepth::Eight {
            // 8 bits can't hold linear light without crushing dark tones; 16 bits is
            // enough to round-trip 8-bit images exactly
            image.convert_depth(BitDepth::Sixteen)?;
        }

        if !is_image_linear {
            trace!("Converting image to linear along affine transform");
            TransferCurve::new(transfer_function, ConversionType::GammaToLinear)
                .execute_impl(image)?;
        }

        if needs_premultiply {
            trace!("Premultiplying alpha along affine transform");
            PremultiplyAlpha::new(AlphaState::PreMultiplied).execute_impl(image)?;
        }

        // The background in the working space: linear light, and premultiplied when
        // the image has alpha (so its colour is scaled by its own alpha).
        let value = |i: usize| background.get(i).copied().unwrap_or(0.0).clamp(0.0, 1.0);
        let alpha_fill = alpha_position.map_or(1.0, value);
        let fills: Vec<f32> = (0..colorspace.num_components())
            .map(|i| {
                if Some(i) == alpha_position {
                    return alpha_fill;
                }
                let mut color_fill = if is_image_linear {
                    value(i)
                } else {
                    transfer_function.linearize(value(i))
                };
                if alpha_position.is_some() && (needs_premultiply || is_premultiplied) {
                    color_fill *= alpha_fill;
                }
                color_fill
            })
            .collect();

        let (w, h) = image.dimensions();
        let (new_w, new_h) = if keep_size {
            (w, h)
        } else {
            get_affine_output_dimensions(w, h, self)
        };
        let depth = image.depth().bit_type();
        // Channel lengths are in bytes
        let pix_size = image.depth().size_of();
        let fill_for = |index: usize| fills.get(index).copied().unwrap_or(0.0);
        // checked above
        let inv = self.inverse().unwrap();
        let (min_x, min_y) = if keep_size {
            (0.0, 0.0)
        } else {
            canvas_origin(w, h, new_w, new_h, self)
        };

        for frame in image.frames_mut() {
            // the output frame, written strip by strip in parallel; each strip reads
            // whatever part of the source its pixels map to
            let num_channels = frame.channels_ref(colorspace, false).len();
            // zeroed allocations, not clones of one: the pages are touched for the
            // first time by the threads that write them
            let mut dest = Frame::new(
                (0..num_channels)
                    .map(|_| Channel::new_with_bit_type(new_w * new_h * pix_size, depth))
                    .collect(),
            );

            macro_rules! transform_frame {
                ($type:ty, $to_fill:expr) => {{
                    let src = frame
                        .channels_ref(colorspace, false)
                        .iter()
                        .map(|c| c.reinterpret_as::<$type>())
                        .collect::<Result<Vec<&[$type]>, _>>()?;
                    let fills: Vec<$type> = (0..num_channels).map(|i| $to_fill(fill_for(i))).collect();

                    Image::par_process_frame_regions::<$type, _>(
                        &mut dest, new_w, new_h, colorspace, false,
                        |region| {
                            for (c, out_band) in region.channels.iter_mut().enumerate() {
                                <$type>::process_rows_filled(
                                    src[c], out_band, region.y_offset, w, h, new_w, &inv, min_x,
                                    min_y, fills[c],
                                );
                            }
                        },
                    )?;
                }};
            }

            match depth {
                BitType::U8 => transform_frame!(u8, |f: f32| (f * 255.0).round() as u8),
                BitType::U16 => transform_frame!(u16, |f: f32| (f * 65535.0).round() as u16),
                BitType::F32 => transform_frame!(f32, |f: f32| f),
                d => return Err(ImageErrors::ImageOperationNotImplemented("affine", d)),
            }

            for (old, new) in frame
                .channels_mut(colorspace, false)
                .iter_mut()
                .zip(dest.channels_mut(colorspace, false))
            {
                core::mem::swap(old, new);
            }
        }

        image.set_dimensions(new_w, new_h);

        if needs_premultiply {
            trace!("Un-premultiplying alpha along affine transform");
            PremultiplyAlpha::new(AlphaState::NonPreMultiplied).execute_impl(image)?;
        }

        if !is_image_linear {
            trace!("Converting image back to gamma along affine transform");
            TransferCurve::new(transfer_function, ConversionType::LinearToGamma)
                .execute_impl(image)?;
        }

        image.convert_depth(original_depth)?;

        Ok(())
    }

    /// Whether the transform has no rotation or shear component,
    /// i.e. it is only a scale and/or translation.
    #[must_use]
    pub fn is_axis_aligned(&self) -> bool {
        self.b.abs() < f32::EPSILON && self.c.abs() < f32::EPSILON
    }
}

impl OperationsTrait for AffineTransform {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // moves whole pixels, so every channel must change together
        zune_image::traits::ChannelMaskSupport::AllChannels
    }

    fn name(&self) -> &'static str {
        "Affine Transform"
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Linear
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        self.execute_with_background(image, 0.0)
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::F32, BitType::U16, BitType::U8]
    }
}

/// An [`AffineTransform`] with a background color, onto a canvas that fits the
/// result or that keeps the image's size
///
/// [`AffineTransform`] itself fills what the image doesn't cover with transparent
/// black and makes the canvas as large as the transformed image. This fills it with
/// a color, and [`keep_size`](Self::keep_size) keeps the canvas where the image was,
/// so what moves out of it is cut off.
///
/// # Example
/// Turn an image 30 degrees on a white background, keeping its size
/// ```
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::affine::{AffineDistort, AffineTransform};
///
/// let mut image = Image::fill(0_u8, ColorSpace::RGB, 40, 20);
/// AffineDistort::new(AffineTransform::rotation(30.0))
///     .with_background_rgba([1.0, 1.0, 1.0, 1.0])
///     .keep_size(true)
///     .execute(&mut image)?;
/// assert_eq!(image.dimensions(), (40, 20));
/// # Ok::<(), zune_image::errors::ImageErrors>(())
/// ```
///
/// # ImageMagick
/// Equivalent to ImageMagick's `-distort AffineProjection` with `-virtual-pixel
/// Background`, and to `+distort` when the size isn't kept. The image is resampled
/// bilinearly in linear light, ImageMagick uses an elliptical filter by default.
#[derive(Debug, Clone, Copy)]
pub struct AffineDistort {
    transform: AffineTransform,
    background: [f32; 4],
    keep_size: bool,
}

impl AffineDistort {
    /// A transform on a transparent black background, onto a canvas that fits it
    #[must_use]
    pub fn new(transform: AffineTransform) -> AffineDistort {
        AffineDistort {
            transform,
            background: [0.0; 4],
            keep_size: false,
        }
    }

    /// Fill what the image doesn't cover with a color, normalized RGBA (each
    /// component `0.0` to `1.0`). Grayscale images get its luminance, and images
    /// without alpha ignore the alpha component.
    #[must_use]
    pub fn with_background_rgba(mut self, rgba: [f32; 4]) -> AffineDistort {
        self.background = rgba;
        self
    }

    /// Keep the image's size and place, instead of making the canvas as large as the
    /// transformed image
    #[must_use]
    pub fn keep_size(mut self, keep_size: bool) -> AffineDistort {
        self.keep_size = keep_size;
        self
    }
}

impl OperationsTrait for AffineDistort {
    fn name(&self) -> &'static str {
        "Affine Distort"
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Linear
    }

    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // moves whole pixels
        zune_image::traits::ChannelMaskSupport::AllChannels
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let colorspace = image.colorspace();
        // colorspaces without an RGB mapping get the background as one value
        let background = rgba_to_channels(colorspace, self.background)
            .unwrap_or_else(|_| vec![self.background[0]; colorspace.num_components()]);
        self.transform
            .transform_image(image, &background, self.keep_size)
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::F32, BitType::U16, BitType::U8]
    }
}

/// Sample types that [`affine_transform_channel`] can resample with bilinear interpolation.
///
/// Implemented for `u8`, `u16` and `f32`.
pub trait BilinearProcess: Copy + Default + Send + Sync {
    /// Fill `out_band`, a horizontal band of output rows starting at row `band_start_y`,
    /// by mapping the centre of each output pixel back through `inv` (the inverse
    /// transform) into `in_channel` and bilinearly interpolating. `min_x`/`min_y` are
    /// the offset of the output canvas in transformed coordinates. Output pixels whose
    /// centre maps outside the input are set to `T::default()`.
    #[allow(clippy::too_many_arguments)]
    fn process_rows(
        in_channel: &[Self], out_band: &mut [Self], band_start_y: usize, in_width: usize,
        in_height: usize, out_width: usize, inv: &AffineTransform, min_x: f32, min_y: f32,
    ) {
        Self::process_rows_filled(
            in_channel,
            out_band,
            band_start_y,
            in_width,
            in_height,
            out_width,
            inv,
            min_x,
            min_y,
            Self::default(),
        );
    }

    /// Like [`process_rows`](Self::process_rows), but pixels that map outside the
    /// input are set to `fill`.
    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    fn process_rows_filled(
        in_channel: &[Self], out_band: &mut [Self], band_start_y: usize, in_width: usize,
        in_height: usize, out_width: usize, inv: &AffineTransform, min_x: f32, min_y: f32,
        fill: Self,
    );
}

/// Split a 16.16 fixed-point sample coordinate (pixel centres at integers) into the
/// index of the pixel at or before it and the 16-bit fraction towards the next one,
/// clamping to the image so edge pixels are extended rather than read out of bounds.
#[inline(always)]
fn split_coord(coord_fx: i64, len: usize) -> (usize, usize, u32) {
    let max_fx = ((len as i64) - 1) << 16;
    let c = coord_fx.clamp(0, max_fx);
    let i0 = (c >> 16) as usize;
    let i1 = (i0 + 1).min(len - 1);
    (i0, i1, (c & 0xFFFF) as u32)
}

/// Shared row loop for every sample type; `lerp` blends four neighbours
/// `(p00, p10, p01, p11)` with 16-bit fractions `fx` and `fy`.
#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn process_rows_generic<T: Copy>(
    in_channel: &[T], out_band: &mut [T], band_start_y: usize, in_width: usize,
    in_height: usize, out_width: usize, inv: &AffineTransform, min_x: f32, min_y: f32,
    fill: T, lerp: impl Fn(T, T, T, T, u32, u32) -> T,
) {
    if in_width == 0 || in_height == 0 || out_width == 0 {
        out_band.fill(fill);
        return;
    }
    const HALF: i64 = 1 << 15;

    let a_fx = (inv.a * 65536.0).round() as i64;
    let c_fx = (inv.c * 65536.0).round() as i64;
    let w = in_width;

    // In "area" coordinates pixel `i` covers `[i, i + 1)`, so a point lies on the
    // image when `0 <= coord < len`.
    let lim_x_fx = ((in_width as i64) << 16) - 1;
    let lim_y_fx = ((in_height as i64) << 16) - 1;

    for (row_idx, out_row) in out_band.chunks_exact_mut(out_width).enumerate() {
        // Centre of the first output pixel of this row, in transformed coordinates
        let x = min_x + 0.5;
        let y = (band_start_y + row_idx) as f32 + 0.5 + min_y;
        // ... mapped back to area coordinates of the source
        let base_x_fx = ((inv.a * x + inv.b * y + inv.tx) * 65536.0).floor() as i64;
        let base_y_fx = ((inv.c * x + inv.d * y + inv.ty) * 65536.0).floor() as i64;

        let mut t_min = 0i64;
        let mut t_max = out_width as i64 - 1;

        update_exact_bounds(a_fx, base_x_fx, lim_x_fx, &mut t_min, &mut t_max);
        update_exact_bounds(c_fx, base_y_fx, lim_y_fx, &mut t_min, &mut t_max);

        if t_min > t_max {
            out_row.fill(fill);
            continue;
        }

        let start = t_min.max(0) as usize;
        let end = (t_max + 1).min(out_width as i64) as usize;

        out_row[..start].fill(fill);
        out_row[end..].fill(fill);

        let mut curr_x_fx = base_x_fx + start as i64 * a_fx;
        let mut curr_y_fx = base_y_fx + start as i64 * c_fx;

        for px in &mut out_row[start..end] {
            // area coordinates -> pixel-centre coordinates
            let (x0, x1, fx) = split_coord(curr_x_fx - HALF, in_width);
            let (y0, y1, fy) = split_coord(curr_y_fx - HALF, in_height);

            let row0 = y0 * w;
            let row1 = y1 * w;
            *px = lerp(
                in_channel[row0 + x0],
                in_channel[row0 + x1],
                in_channel[row1 + x0],
                in_channel[row1 + x1],
                fx,
                fy,
            );

            curr_x_fx += a_fx;
            curr_y_fx += c_fx;
        }
    }
}

// -----------------------------------------------------------------------------
// u8 Specialization: 8-bit weights, accumulated in u32
// -----------------------------------------------------------------------------
impl BilinearProcess for u8 {
    fn process_rows_filled(
        in_channel: &[Self], out_band: &mut [Self], band_start_y: usize, in_width: usize,
        in_height: usize, out_width: usize, inv: &AffineTransform, min_x: f32, min_y: f32,
        fill: Self,
    ) {
        process_rows_generic(
            in_channel,
            out_band,
            band_start_y,
            in_width,
            in_height,
            out_width,
            inv,
            min_x,
            min_y,
            fill,
            |p00, p10, p01, p11, fx, fy| {
                let fx = fx >> 8;
                let fy = fy >> 8;
                let (ifx, ify) = (256 - fx, 256 - fy);
                let sum = u32::from(p00) * ifx * ify
                    + u32::from(p10) * fx * ify
                    + u32::from(p01) * ifx * fy
                    + u32::from(p11) * fx * fy;
                ((sum + 32_768) >> 16) as u8
            },
        );
    }
}

// -----------------------------------------------------------------------------
// u16 Specialization: 16-bit weights, accumulated in u64
// -----------------------------------------------------------------------------
impl BilinearProcess for u16 {
    fn process_rows_filled(
        in_channel: &[Self], out_band: &mut [Self], band_start_y: usize, in_width: usize,
        in_height: usize, out_width: usize, inv: &AffineTransform, min_x: f32, min_y: f32,
        fill: Self,
    ) {
        process_rows_generic(
            in_channel,
            out_band,
            band_start_y,
            in_width,
            in_height,
            out_width,
            inv,
            min_x,
            min_y,
            fill,
            |p00, p10, p01, p11, fx, fy| {
                let (fx, fy) = (u64::from(fx), u64::from(fy));
                let (ifx, ify) = (65_536 - fx, 65_536 - fy);
                let sum = u64::from(p00) * ifx * ify
                    + u64::from(p10) * fx * ify
                    + u64::from(p01) * ifx * fy
                    + u64::from(p11) * fx * fy;
                ((sum + (1 << 31)) >> 32) as u16
            },
        );
    }
}

// -----------------------------------------------------------------------------
// f32 Specialization
// -----------------------------------------------------------------------------
impl BilinearProcess for f32 {
    fn process_rows_filled(
        in_channel: &[Self], out_band: &mut [Self], band_start_y: usize, in_width: usize,
        in_height: usize, out_width: usize, inv: &AffineTransform, min_x: f32, min_y: f32,
        fill: Self,
    ) {
        process_rows_generic(
            in_channel,
            out_band,
            band_start_y,
            in_width,
            in_height,
            out_width,
            inv,
            min_x,
            min_y,
            fill,
            |p00, p10, p01, p11, fx, fy| {
                let fx = fx as f32 * (1.0 / 65536.0);
                let fy = fy as f32 * (1.0 / 65536.0);
                let (ifx, ify) = (1.0 - fx, 1.0 - fy);
                p00 * ifx * ify + p10 * fx * ify + p01 * ifx * fy + p11 * fx * fy
            },
        );
    }
}

/// The `(width, height)` of the smallest canvas that holds a `width × height`
/// image after it has been mapped through `transform`.
#[must_use]
pub fn get_affine_output_dimensions(
    width: usize, height: usize, transform: &AffineTransform,
) -> (usize, usize) {
    let corners = [
        (0.0_f32, 0.0_f32),
        (width as f32, 0.0),
        (0.0, height as f32),
        (width as f32, height as f32),
    ];

    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;

    for (x, y) in corners {
        let (tx, ty) = transform.transform_point(x, y);
        min_x = min_x.min(tx);
        max_x = max_x.max(tx);
        min_y = min_y.min(ty);
        max_y = max_y.max(ty);
    }

    // Rotations by multiples of 90° leave tiny float errors (cos(90°) is not exactly 0),
    // which would otherwise round e.g. 4.0000002 up to a whole extra row or column.
    const SLACK: f32 = 1e-3;
    (
        ((max_x - min_x - SLACK).ceil() as usize).max(1),
        ((max_y - min_y - SLACK).ceil() as usize).max(1),
    )
}

/// Apply `transform` to a single channel using bilinear interpolation.
///
/// `out_channel` should be `out_width × out_height`, normally the size given by
/// [`get_affine_output_dimensions`]. Output pixels whose centre maps outside the input
/// are set to `T::default()` (zero); pixels near the edge reuse the nearest edge pixel.
/// Does nothing if `transform` is not invertible.
#[allow(clippy::too_many_arguments)]
pub fn affine_transform_channel<T>(
    in_channel: &[T], out_channel: &mut [T], in_width: usize, in_height: usize, out_width: usize,
    out_height: usize, transform: &AffineTransform,
) where
    T: BilinearProcess,
{
    affine_transform_channel_filled(
        in_channel,
        out_channel,
        in_width,
        in_height,
        out_width,
        out_height,
        transform,
        T::default(),
    );
}

/// The position in the transformed space of the output canvas's top-left corner
///
/// The canvas is the transformed extent of the `in_width × in_height` input,
/// rounded up to whole pixels (`out_width × out_height`); the image is centred in
/// it, so the rounding is shared between both sides.
fn canvas_origin(
    in_width: usize, in_height: usize, out_width: usize, out_height: usize,
    transform: &AffineTransform,
) -> (f32, f32) {
    let corners = [
        (0.0_f32, 0.0_f32),
        (in_width as f32, 0.0),
        (0.0, in_height as f32),
        (in_width as f32, in_height as f32),
    ];
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for (x, y) in corners {
        let (cx, cy) = transform.transform_point(x, y);
        min_x = min_x.min(cx);
        min_y = min_y.min(cy);
        max_x = max_x.max(cx);
        max_y = max_y.max(cy);
    }
    (
        min_x - (out_width as f32 - (max_x - min_x)) / 2.0,
        min_y - (out_height as f32 - (max_y - min_y)) / 2.0,
    )
}

/// [`affine_transform_channel`], filling pixels outside the input with `fill`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn affine_transform_channel_filled<T>(
    in_channel: &[T], out_channel: &mut [T], in_width: usize, in_height: usize, out_width: usize,
    out_height: usize, transform: &AffineTransform, fill: T,
) where
    T: BilinearProcess,
{
    let Some(inv) = transform.inverse() else {
        return;
    };
    if out_width == 0 || out_height == 0 {
        return;
    }

    let (min_x, min_y) = canvas_origin(in_width, in_height, out_width, out_height, transform);

    T::process_rows_filled(
        in_channel,
        out_channel,
        0,
        in_width,
        in_height,
        out_width,
        &inv,
        min_x,
        min_y,
        fill,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    // -------------------------------------------------------------------------
    // AffineTransform unit tests
    // -------------------------------------------------------------------------

    #[test]
    fn identity_transform_point() {
        let t = AffineTransform::identity();
        let (x, y) = t.transform_point(3.0, 7.0);
        assert!((x - 3.0).abs() < 1e-5);
        assert!((y - 7.0).abs() < 1e-5);
    }

    #[test]
    fn translation_moves_point() {
        let t = AffineTransform::translation(10.0, -5.0);
        let (x, y) = t.transform_point(1.0, 1.0);
        assert!((x - 11.0).abs() < 1e-5);
        assert!((y + 4.0).abs() < 1e-5);
    }

    #[test]
    fn scale_doubles_coordinates() {
        let t = AffineTransform::scale(2.0, 3.0);
        let (x, y) = t.transform_point(4.0, 5.0);
        assert!((x - 8.0).abs() < 1e-5);
        assert!((y - 15.0).abs() < 1e-5);
    }

    #[test]
    fn rotation_90_degrees() {
        // 90° CCW: (1,0) → (0,1)
        let t = AffineTransform::rotation(90.0);
        let (x, y) = t.transform_point(1.0, 0.0);
        assert!((x - 0.0).abs() < 1e-5, "x={x}");
        assert!((y - 1.0).abs() < 1e-5, "y={y}");
    }

    #[test]
    fn rotation_360_is_identity() {
        let t = AffineTransform::rotation(360.0);
        let (x, y) = t.transform_point(5.0, 3.0);
        assert!((x - 5.0).abs() < 1e-4);
        assert!((y - 3.0).abs() < 1e-4);
    }

    #[test]
    fn inverse_of_translation() {
        let t = AffineTransform::translation(7.0, -3.0);
        let inv = t.inverse().expect("translation is invertible");
        // inv should translate by (-7, 3)
        let (x, y) = inv.transform_point(10.0, 5.0);
        assert!((x - 3.0).abs() < 1e-5);
        assert!((y - 8.0).abs() < 1e-5);
    }

    #[test]
    fn forward_then_inverse_is_identity() {
        let t = AffineTransform::rotation(37.0)
            .then(&AffineTransform::scale(1.5, 0.8))
            .then(&AffineTransform::translation(20.0, -10.0));
        let inv = t.inverse().expect("composed transform must be invertible");

        let pts = [(0.0f32, 0.0f32), (100.0, 0.0), (0.0, 100.0), (50.0, 50.0)];
        for (px, py) in pts {
            let (fx, fy) = t.transform_point(px, py);
            let (rx, ry) = inv.transform_point(fx, fy);
            assert!((rx - px).abs() < 1e-3, "x round-trip failed: {rx} vs {px}");
            assert!((ry - py).abs() < 1e-3, "y round-trip failed: {ry} vs {py}");
        }
    }

    #[test]
    fn singular_matrix_has_no_inverse() {
        // Collapses the plane to a line — determinant is zero
        let t = AffineTransform::new(1.0, 2.0, 2.0, 4.0, 0.0, 0.0);
        assert!(t.inverse().is_none());
    }

    #[test]
    fn then_composition_order() {
        // Translate then scale ≠ scale then translate
        let a = AffineTransform::translation(10.0, 0.0);
        let b = AffineTransform::scale(2.0, 1.0);
        let ab = a.then(&b);
        let ba = b.then(&a);

        let (abx, _) = ab.transform_point(0.0, 0.0); // (0+10)*2 = 20
        let (bax, _) = ba.transform_point(0.0, 0.0); // 0*2+10 = 10
        assert!((abx - 10.0).abs() < 1e-5);
        assert!((bax - 20.0).abs() < 1e-5);
    }

    #[test]
    fn is_axis_aligned_for_scale_and_translate() {
        let t = AffineTransform::scale(2.0, 3.0).then(&AffineTransform::translation(5.0, 5.0));
        assert!(t.is_axis_aligned());
    }

    #[test]
    fn is_not_axis_aligned_for_rotation() {
        let t = AffineTransform::rotation(45.0);
        assert!(!t.is_axis_aligned());
    }

    // -------------------------------------------------------------------------
    // Output dimension tests
    // -------------------------------------------------------------------------

    #[test]
    fn identity_preserves_dimensions() {
        let t = AffineTransform::identity();
        let (w, h) = get_affine_output_dimensions(100, 80, &t);
        assert_eq!(w, 100);
        assert_eq!(h, 80);
    }

    #[test]
    fn scale_2x_doubles_dimensions() {
        let t = AffineTransform::scale(2.0, 2.0);
        let (w, h) = get_affine_output_dimensions(50, 40, &t);
        assert_eq!(w, 100);
        assert_eq!(h, 80);
    }

    #[test]
    fn rotation_45_degrees_output_size() {
        // A 10×10 image rotated 45° fits in a ceil(10*√2) × ceil(10*√2) box
        let t = AffineTransform::rotation(45.0);
        let (w, h) = get_affine_output_dimensions(10, 10, &t);
        let expected = (10.0_f32 * 2.0_f32.sqrt()).ceil() as usize;
        // Allow ±1 pixel for floating-point rounding
        assert!(
            (w as i64 - expected as i64).abs() <= 1,
            "w={w} expected≈{expected}"
        );
        assert!(
            (h as i64 - expected as i64).abs() <= 1,
            "h={h} expected≈{expected}"
        );
    }

    #[test]
    fn rotation_180_preserves_dimensions() {
        let t = AffineTransform::rotation(180.0);
        let (w, h) = get_affine_output_dimensions(100, 80, &t);
        // 180° flip — bounding box is the same size
        assert!((w as i64 - 100).abs() <= 1);
        assert!((h as i64 - 80).abs() <= 1);
    }

    // -------------------------------------------------------------------------
    // Pixel-level channel transform tests
    // -------------------------------------------------------------------------

    fn solid_channel(w: usize, h: usize, val: u8) -> Vec<u8> {
        vec![val; w * h]
    }

    #[test]
    fn identity_channel_is_unchanged() {
        let w = 8usize;
        let h = 8usize;
        let input = (0..w * h).map(|i| i as u8).collect::<Vec<_>>();
        let t = AffineTransform::identity();
        let (ow, oh) = get_affine_output_dimensions(w, h, &t);
        let mut output = vec![0u8; ow * oh];
        affine_transform_channel(&input, &mut output, w, h, ow, oh, &t);
        // Centre pixels should match (edges may differ due to clamping)
        for row in 1..h - 1 {
            for col in 1..w - 1 {
                assert_eq!(
                    output[row * ow + col],
                    input[row * w + col],
                    "mismatch at ({col},{row})"
                );
            }
        }
    }

    #[test]
    fn solid_image_survives_rotation() {
        // A uniform image rotated by any angle must stay uniform in all
        // non-background (non-zero) output pixels.
        let (w, h) = (20, 20);
        let val = 128u8;
        let input = solid_channel(w, h, val);

        for angle in [30.0f32, 45.0, 90.0, 180.0] {
            let t = AffineTransform::rotation(angle);
            let (ow, oh) = get_affine_output_dimensions(w, h, &t);
            let mut output = vec![0u8; ow * oh];
            affine_transform_channel(&input, &mut output, w, h, ow, oh, &t);

            // Interior output pixels (away from transparent border) must be val
            let interior: Vec<u8> = output.iter().cloned().filter(|&p| p > 0).collect();
            let all_correct = interior.iter().all(|&p| (p as i32 - val as i32).abs() <= 2);
            assert!(
                all_correct,
                "rotation {angle}°: some non-border pixels deviate from {val}: {:?}",
                interior
                    .iter()
                    .filter(|&&p| (p as i32 - val as i32).abs() > 2)
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn singular_transform_leaves_output_empty() {
        // A singular transform has no inverse; the channel fn should leave
        // the output zeroed rather than panicking.
        let (w, h) = (10, 10);
        let input = vec![255u8; w * h];
        let singular = AffineTransform::new(1.0, 2.0, 2.0, 4.0, 0.0, 0.0);
        // Use a fallback output size since get_affine_output_dimensions may
        // return degenerate values — just test for no panic.
        let mut output = vec![0u8; w * h];
        // Should not panic
        affine_transform_channel(&input, &mut output, w, h, w, h, &singular);
        assert!(
            output.iter().all(|&p| p == 0),
            "singular transform should produce all-zero output"
        );
    }

    // -------------------------------------------------------------------------
    // Fixed-point arithmetic edge cases
    // -------------------------------------------------------------------------

    #[test]
    fn div_floor_matches_floor_division() {
        for a in -20i64..=20 {
            for b in [-3i64, -1, 1, 3, 7] {
                let expected = (a as f64 / b as f64).floor() as i64;
                assert_eq!(div_floor(a, b), expected, "div_floor({a},{b})");
            }
        }
    }

    #[test]
    fn div_ceil_matches_ceil_division() {
        for a in -20i64..=20 {
            for b in [-3i64, -1, 1, 3, 7] {
                let expected = (a as f64 / b as f64).ceil() as i64;
                assert_eq!(div_ceil(a, b), expected, "div_ceil({a},{b})");
            }
        }
    }

    // -------------------------------------------------------------------------
    // Edge handling and canvas placement
    // -------------------------------------------------------------------------

    fn pattern(depth: BitDepth) -> Image {
        let mut img = Image::from_fn::<u8, _>(6, 4, zune_core::colorspace::ColorSpace::RGB, |y, x, p| {
            p[0] = (x * 40 + y) as u8;
            p[1] = (y * 60 + x) as u8;
            p[2] = 128;
        });
        img.convert_depth(depth).unwrap();
        img
    }

    #[test]
    fn identity_is_exact_for_every_depth() {
        for depth in [BitDepth::Eight, BitDepth::Sixteen, BitDepth::Float32] {
            let mut img = pattern(depth);
            AffineTransform::identity().execute(&mut img).unwrap();
            assert_eq!(img.dimensions(), (6, 4));
            assert_eq!(img.flatten_to_u8(), pattern(depth).flatten_to_u8(), "{depth:?}");
        }
    }

    #[test]
    fn scale_keeps_edges_filled() {
        for depth in [BitDepth::Eight, BitDepth::Sixteen, BitDepth::Float32] {
            let mut img = Image::fill(200_u8, zune_core::colorspace::ColorSpace::RGB, 5, 3);
            img.convert_depth(depth).unwrap();
            AffineTransform::scale(2.0, 2.0).execute(&mut img).unwrap();
            assert_eq!(img.dimensions(), (10, 6));
            assert!(img.flatten_to_u8()[0].iter().all(|&v| v == 200), "{depth:?}");
        }
    }

    #[test]
    fn one_pixel_wide_images_are_kept() {
        let mut img = Image::fill(77_u8, zune_core::colorspace::ColorSpace::Luma, 1, 5);
        AffineTransform::scale(3.0, 1.0).execute(&mut img).unwrap();
        assert_eq!(img.dimensions(), (3, 5));
        assert!(img.flatten_to_u8()[0].iter().all(|&v| v == 77));
    }

    #[test]
    fn quarter_turns_match_the_exact_rotation() {
        use crate::rotate::Rotate;
        for angle in [90.0, -90.0, 180.0] {
            let mut affine = pattern(BitDepth::Eight);
            AffineTransform::rotation(angle).execute(&mut affine).unwrap();
            let mut exact = pattern(BitDepth::Eight);
            Rotate::new(angle).execute(&mut exact).unwrap();
            assert_eq!(affine.dimensions(), exact.dimensions(), "{angle}");
            assert_eq!(affine.flatten_to_u8(), exact.flatten_to_u8(), "{angle}");
        }
    }

    #[test]
    fn rotate_fills_corners_with_background() {
        use crate::rotate::Rotate;
        use zune_core::colorspace::ColorSpace;

        let mut img = Image::fill(0_u8, ColorSpace::RGB, 6, 6);
        Rotate::new_with_bg_color(45.0, 1.0).execute(&mut img).unwrap();
        let (w, h) = img.dimensions();
        let px = &img.flatten_to_u8()[0];
        assert_eq!(&px[0..3], &[255, 255, 255], "top-left corner is background");
        let centre = ((h / 2) * w + w / 2) * 3;
        assert_eq!(&px[centre..centre + 3], &[0, 0, 0], "centre is image");

        // with alpha, 0.0 is transparent and 1.0 opaque white
        let mut img = Image::fill(200_u8, ColorSpace::RGBA, 6, 6);
        Rotate::new_with_bg_color(45.0, 0.0).execute(&mut img).unwrap();
        assert_eq!(&img.flatten_to_u8()[0][0..4], &[0, 0, 0, 0]);
        let mut img = Image::fill(0_u8, ColorSpace::RGBA, 6, 6);
        Rotate::new_with_bg_color(45.0, 1.0).execute(&mut img).unwrap();
        assert_eq!(&img.flatten_to_u8()[0][0..4], &[255, 255, 255, 255]);
    }

    #[test]
    fn rotated_square_is_centred_in_its_canvas() {
        use crate::rotate::Rotate;
        use zune_core::colorspace::ColorSpace;

        let mut img = Image::fill(255_u8, ColorSpace::Luma, 6, 6);
        Rotate::new(45.0).execute(&mut img).unwrap();
        let (w, h) = img.dimensions();
        let px = &img.flatten_to_u8()[0];
        for y in 0..h {
            for x in 0..w {
                // symmetric under a half turn
                let a = px[y * w + x];
                let b = px[(h - 1 - y) * w + (w - 1 - x)];
                assert!(a.abs_diff(b) <= 1, "({x},{y}) {a} vs {b}");
            }
        }
    }

    #[test]
    fn distort_keeps_the_size_and_fills() {
        use zune_core::colorspace::ColorSpace;
        let mut image = Image::fill(0_u8, ColorSpace::RGB, 20, 10);
        // move 5 pixels right: the first 5 columns are the background
        AffineDistort::new(AffineTransform::translation(5.0, 0.0))
            .with_background_rgba([1.0, 0.0, 0.0, 1.0])
            .keep_size(true)
            .execute(&mut image)
            .unwrap();
        assert_eq!(image.dimensions(), (20, 10));
        let pixels = image.flatten_to_u8();
        let row = &pixels[0][..20 * 3];
        assert_eq!(&row[..3], &[255, 0, 0]);
        assert_eq!(&row[4 * 3..5 * 3], &[255, 0, 0]);
        assert_eq!(&row[5 * 3..6 * 3], &[0, 0, 0]);
        assert_eq!(&row[19 * 3..], &[0, 0, 0]);

        // a gray image gets the luminance of the color
        let mut gray = Image::fill(0_u8, ColorSpace::Luma, 20, 10);
        AffineDistort::new(AffineTransform::rotation(30.0))
            .with_background_rgba([1.0, 1.0, 1.0, 1.0])
            .execute(&mut gray)
            .unwrap();
        assert!(gray.dimensions().0 > 20);
        assert_eq!(gray.flatten_to_u8()[0][0], 255);
    }

}
