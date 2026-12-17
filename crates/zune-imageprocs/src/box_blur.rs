//! Box blur: each pixel becomes the mean of a square window around it.
//!
//! See [`BoxBlur`]. Its cost does not depend on the radius.
use core::f32;

use zune_core::bit_depth::BitType;
use zune_core::log::trace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::planar_regions::PlanarRegionOut;
use zune_image::traits::{OperationColorValues, OperationsTrait};

use crate::mathops::{compute_mod_u32, fastdiv_u32};
use crate::traits::NumOps;

/// A fast Box Blur filter operation.
///
/// A box blur is a spatial domain linear filter where each pixel in the resulting image
/// has a value equal to the average value of its neighboring pixels. It acts as a low-pass
/// filter, blurring the image by reducing sharp localized changes in pixel values.
///
/// # Algorithmic Details
///
/// This implementation is highly optimized:
/// 1. **Separable Passes:** A 2D box blur is mathematically separable. This applies a 1D
///    horizontal blur, transposes the image, applies a second 1D horizontal blur, and
///    transposes back. This reduces algorithmic complexity from $O(R^2)$ to $O(R)$.
/// 2. **Sliding Window:** During the 1D passes, it uses a sliding window (moving average)
///    accumulator. Instead of summing all pixels in the radius for every pixel, it simply
///    adds the incoming pixel and subtracts the outgoing pixel, dropping the per-pixel
///    complexity to $O(1)$ regardless of the radius size.
/// 3. **Fast Division:** Replaces expensive integer division in the inner loop with
///    multiplication by a constant (`fastdiv_u32`).
///
/// # Threads
///
/// If the `threads` feature is enabled, this operation automatically parallelizes processing
/// across the image's color channels.
///
/// # Example
///
/// ```rust
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::errors::ImageErrors;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::box_blur::BoxBlur;
///
/// let blur = BoxBlur::new(5);
/// let mut image = Image::fill(10_u8, ColorSpace::RGB, 100, 100);
/// blur.execute(&mut image)?;
/// # Ok::<(), ImageErrors>(())
/// ```
#[derive(Default)]
pub struct BoxBlur {
    radius: usize,
}

impl BoxBlur {
    /// Create a box blur with the given `radius` in pixels.
    ///
    /// The window is `2 * radius + 1` pixels wide; even radii are rounded up to the
    /// next odd value and radii of `0` or `1` leave the image unchanged.
    #[must_use]
    pub fn new(radius: usize) -> BoxBlur {
        BoxBlur { radius }
    }
}

impl OperationsTrait for BoxBlur {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // each channel is processed on its own through the masked region helpers
        zune_image::traits::ChannelMaskSupport::Native
    }

    fn name(&self) -> &'static str {
        "Box blur"
    }
    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Linear
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let (width, height) = image.dimensions();
        let mut radius = self.radius;
        if width == 0 || height == 0 || radius <= 1 {
            return Ok(());
        }
        if radius.is_multiple_of(2) {
            radius += 1;
        }
        trace!("Running box blur, strips of rows in parallel");

        // two passes, as in the gaussian blur: horizontal from the image into a
        // copy of it, then vertical from the copy back into the image. Each pass
        // reads anywhere in its source and writes only its own strip.
        let mut scratch = image.clone();

        match image.depth().bit_type() {
            BitType::U8 => {
                image.par_process_regions_out_of_place::<u8, _>(&mut scratch, false, |region| {
                    horizontal_region(region, radius);
                })?;
                scratch.par_process_regions_out_of_place::<u8, _>(image, false, |region| {
                    vertical_region(region, radius);
                })?;
            }
            BitType::U16 => {
                image.par_process_regions_out_of_place::<u16, _>(&mut scratch, false, |region| {
                    horizontal_region(region, radius);
                })?;
                scratch.par_process_regions_out_of_place::<u16, _>(image, false, |region| {
                    vertical_region(region, radius);
                })?;
            }
            BitType::F32 => {
                image.par_process_regions_out_of_place::<f32, _>(&mut scratch, false, |region| {
                    horizontal_region_f32(region, radius);
                })?;
                scratch.par_process_regions_out_of_place::<f32, _>(image, false, |region| {
                    vertical_region_f32(region, radius);
                })?;
            }
            d => return Err(ImageErrors::ImageOperationNotImplemented("box_blur", d)),
        }

        Ok(())
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }
}

/// Box blur a single `width × height` channel of `u16` samples in place.
///
/// `scratch_space` must be at least as long as `in_out_image`; it holds the
/// result of the horizontal pass. See [`BoxBlur::new`] for how `radius` is treated.
pub fn box_blur_u16(
    in_out_image: &mut [u16], scratch_space: &mut [u16], width: usize, height: usize,
    mut radius: usize,
) {
    if width == 0 || radius <= 1 {
        return;
    }
    if radius.is_multiple_of(2) {
        radius += 1;
    }

    // Horizontal pass: reads from in_out_image, writes to scratch_space
    box_blur_inner(in_out_image, scratch_space, width, radius);
    // Vertical pass: reads from scratch_space, writes DIRECTLY back to in_out_image
    box_blur_vertical_inner(scratch_space, in_out_image, width, height, radius);
}

/// Box blur a single `width × height` channel of `u8` samples in place.
///
/// `scratch_space` must be at least as long as `in_out_image`; it holds the
/// result of the horizontal pass. See [`BoxBlur::new`] for how `radius` is treated.
pub fn box_blur_u8(
    in_out_image: &mut [u8], scratch_space: &mut [u8], width: usize, height: usize,
    mut radius: usize,
) {
    if width == 0 || radius <= 1 {
        return;
    }
    if radius.is_multiple_of(2) {
        radius += 1;
    }

    box_blur_inner(in_out_image, scratch_space, width, radius);
    box_blur_vertical_inner(scratch_space, in_out_image, width, height, radius);
}

/// Box blur a single `width × height` channel of `f32` samples in place.
///
/// `scratch_space` must be at least as long as `in_out_image`; it holds the
/// result of the horizontal pass. See [`BoxBlur::new`] for how `radius` is treated.
pub fn box_blur_f32(
    in_out_image: &mut [f32], scratch_space: &mut [f32], width: usize, height: usize,
    mut radius: usize,
) {
    if width == 0 || radius <= 1 {
        return;
    }
    if radius.is_multiple_of(2) {
        radius += 1;
    }

    box_blur_f32_inner(in_out_image, scratch_space, width, radius);
    box_blur_f32_vertical_inner(scratch_space, in_out_image, width, height, radius);
}

// --------------------------------------------------------------------------
// 1D Horizontal Passes
// --------------------------------------------------------------------------

/// The horizontal pass for one strip: each row of the strip, read from the
/// source, blurred into the destination strip. Rows are independent.
fn horizontal_region<T>(region: &mut PlanarRegionOut<'_, T>, radius: usize)
where
    T: Copy + NumOps<T>,
    u32: core::convert::From<T>,
{
    let (start, end) = strip_bounds(region);
    for (src, dest) in region.src_channels.iter().zip(region.dest_channels.iter_mut()) {
        // a single column is left as it is: the destination already holds it
        box_blur_inner(&src[start..end], dest, region.width, radius);
    }
}

/// [`horizontal_region`] for `f32` samples
fn horizontal_region_f32(region: &mut PlanarRegionOut<'_, f32>, radius: usize) {
    let (start, end) = strip_bounds(region);
    for (src, dest) in region.src_channels.iter().zip(region.dest_channels.iter_mut()) {
        box_blur_f32_inner(&src[start..end], dest, region.width, radius);
    }
}

/// The sample range of a strip's rows in a whole source channel
fn strip_bounds<T>(region: &PlanarRegionOut<'_, T>) -> (usize, usize) {
    let start = region.y_offset * region.width;
    (start, start + region.height * region.width)
}

/// The vertical pass for one strip: the window around each output row reaches
/// into the rows of other strips, which the source holds whole
fn vertical_region<T>(region: &mut PlanarRegionOut<'_, T>, radius: usize)
where
    T: Copy + NumOps<T>,
    u32: core::convert::From<T>,
{
    let (width, y_offset, strip_height) = (region.width, region.y_offset, region.height);
    for (src, dest) in region.src_channels.iter().zip(region.dest_channels.iter_mut()) {
        box_blur_vertical_strip(src, dest, width, y_offset, strip_height, radius);
    }
}

/// [`vertical_region`] for `f32` samples
fn vertical_region_f32(region: &mut PlanarRegionOut<'_, f32>, radius: usize) {
    let (width, y_offset, strip_height) = (region.width, region.y_offset, region.height);
    for (src, dest) in region.src_channels.iter().zip(region.dest_channels.iter_mut()) {
        box_blur_f32_vertical_strip(src, dest, width, y_offset, strip_height, radius);
    }
}

/// The vertical box blur of rows `y_offset..y_offset + strip_height` of
/// `in_image` (a whole channel), into `out_strip`
///
/// Rows above the top and below the bottom of the image repeat the edge rows.
/// The sums are integers, so the result does not depend on where strips start.
#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)] // rows of an image fit in isize
pub(crate) fn box_blur_vertical_strip<T>(
    in_image: &[T], out_strip: &mut [T], width: usize, y_offset: usize, strip_height: usize,
    radius: usize,
) where
    T: Copy + NumOps<T>,
    u32: core::convert::From<T>,
{
    if width == 0 || strip_height == 0 {
        return;
    }
    let height = in_image.len() / width;
    let m_radius = compute_mod_u32(((radius * 2) + 1) as u64);
    // the row of an offset that may fall outside the image
    let row = |y: isize| y.clamp(0, height as isize - 1) as usize;
    let (top, r) = (y_offset as isize, radius as isize);

    for x in 0..width {
        let mut accumulator: u32 = 0;
        for y in top - r..=top + r {
            accumulator += u32::from(in_image[row(y) * width + x]);
        }
        out_strip[x] = T::from_u32(fastdiv_u32(accumulator, m_radius));

        for dy in 1..strip_height {
            let y = top + dy as isize;
            accumulator += u32::from(in_image[row(y + r) * width + x]);
            accumulator -= u32::from(in_image[row(y - r - 1) * width + x]);
            out_strip[dy * width + x] = T::from_u32(fastdiv_u32(accumulator, m_radius));
        }
    }
}

/// [`box_blur_vertical_strip`] for `f32` samples, summed in `f64`
#[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)] // rows of an image fit in isize
pub(crate) fn box_blur_f32_vertical_strip(
    in_image: &[f32], out_strip: &mut [f32], width: usize, y_offset: usize, strip_height: usize,
    radius: usize,
) {
    if width == 0 || strip_height == 0 {
        return;
    }
    let height = in_image.len() / width;
    let recip = 1.0 / ((radius * 2) + 1) as f64;
    let row = |y: isize| y.clamp(0, height as isize - 1) as usize;
    let (top, r) = (y_offset as isize, radius as isize);

    for x in 0..width {
        let mut accumulator: f64 = 0.0;
        for y in top - r..=top + r {
            accumulator += f64::from(in_image[row(y) * width + x]);
        }
        out_strip[x] = (accumulator * recip) as f32;

        for dy in 1..strip_height {
            let y = top + dy as isize;
            accumulator += f64::from(in_image[row(y + r) * width + x]);
            accumulator -= f64::from(in_image[row(y - r - 1) * width + x]);
            out_strip[dy * width + x] = (accumulator * recip) as f32;
        }
    }
}

pub(crate) fn box_blur_inner<T>(in_image: &[T], out_image: &mut [T], width: usize, radius: usize)
where
    T: Copy + NumOps<T>,
    u32: core::convert::From<T>,
{
    let diameter = (radius * 2) + 1;
    if width <= 1 || diameter <= 1 {
        return;
    }
    let m_radius = compute_mod_u32(diameter as u64);

    for (stride_in, stride_out) in in_image
        .chunks_exact(width)
        .zip(out_image.chunks_exact_mut(width))
    {
        let mut accumulator: u32 = 0;

        // Setup initial window for x = 0
        accumulator += (radius as u32) * u32::from(stride_in[0]);
        let safe_r = radius.min(width - 1);
        for x in 0..=safe_r {
            accumulator += u32::from(stride_in[x]);
        }
        if radius > safe_r {
            accumulator += ((radius - safe_r) as u32) * u32::from(*stride_in.last().unwrap());
        }

        stride_out[0] = T::from_u32(fastdiv_u32(accumulator, m_radius));

        // FAST PATH: If the image is wide enough, split into Left, Middle, and Right
        if width > diameter {
            // 1. LEFT edge (Ramp-up)
            // 'leaving' is clamped to 0. 'entering' is x + radius.
            let clamped_leaving = u32::from(stride_in[0]);
            for x in 1..=radius {
                let entering = u32::from(stride_in[x + radius]);
                accumulator = accumulator + entering - clamped_leaving;
                stride_out[x] = T::from_u32(fastdiv_u32(accumulator, m_radius));
            }

            // 2. STEADY STATE (Middle)
            // No bounds checking, no branches! We zip three slices of the EXACT same length.
            let leaving_slice = &stride_in[0..(width - diameter)];
            let entering_slice = &stride_in[diameter..width];
            let out_slice = &mut stride_out[(radius + 1)..(width - radius)];

            for ((&leaving, &entering), out) in leaving_slice
                .iter()
                .zip(entering_slice.iter())
                .zip(out_slice.iter_mut())
            {
                // Using wrapping ops just in case, though standard +/- is usually fine here
                accumulator = accumulator
                    .wrapping_add(u32::from(entering))
                    .wrapping_sub(u32::from(leaving));

                *out = T::from_u32(fastdiv_u32(accumulator, m_radius));
            }

            // 3. RIGHT edge
            // 'entering' is clamped to the last pixel. 'leaving' continues to increment.
            let clamped_entering = u32::from(stride_in[width - 1]);
            for x in (width - radius)..width {
                let leaving = u32::from(stride_in[x - radius - 1]);
                accumulator = accumulator + clamped_entering - leaving;
                stride_out[x] = T::from_u32(fastdiv_u32(accumulator, m_radius));
            }
        } else {
            // SLOW PATH: For very small images or huge radii, fallback to the safe branchy version.
            for x in 1..width {
                let leaving = if x <= radius { stride_in[0] } else { stride_in[x - radius - 1] };
                let right_idx = (x + radius).min(width - 1);
                let entering = stride_in[right_idx];

                accumulator = accumulator + u32::from(entering) - u32::from(leaving);
                stride_out[x] = T::from_u32(fastdiv_u32(accumulator, m_radius));
            }
        }
    }
}

pub(crate) fn box_blur_f32_inner(
    in_image: &[f32], out_image: &mut [f32], width: usize, radius: usize,
) {
    let diameter = (radius * 2) + 1;
    if width <= 1 || diameter <= 1 {
        return;
    }
    let recip = 1.0 / (diameter as f64);

    for (stride_in, stride_out) in in_image
        .chunks_exact(width)
        .zip(out_image.chunks_exact_mut(width))
    {
        let mut accumulator: f64 = 0.0;

        accumulator += (radius as f64) * f64::from(stride_in[0]);
        let safe_r = radius.min(width - 1);
        for x in 0..=safe_r {
            accumulator += f64::from(stride_in[x]);
        }
        if radius > safe_r {
            accumulator += ((radius - safe_r) as f64) * f64::from(*stride_in.last().unwrap());
        }

        stride_out[0] = (accumulator * recip) as f32;

        for x in 1..width {
            let leaving = if x <= radius {
                f64::from(stride_in[0])
            } else {
                f64::from(stride_in[x - radius - 1])
            };
            let right_idx = (x + radius).min(width - 1);
            let entering = f64::from(stride_in[right_idx]);

            accumulator += entering;
            accumulator -= leaving;

            stride_out[x] = (accumulator * recip) as f32;
        }
    }
}

// --------------------------------------------------------------------------
// 1D Vertical Passes (Column Striding)
// --------------------------------------------------------------------------

pub(crate) fn box_blur_vertical_inner<T>(
    in_image: &[T], out_image: &mut [T], width: usize, height: usize, radius: usize,
) where
    T: Copy + NumOps<T>,
    u32: core::convert::From<T>,
{
    let diameter = (radius * 2) + 1;
    if height <= 1 || diameter <= 1 {
        return;
    }
    let m_radius = compute_mod_u32(diameter as u64);

    for x in 0..width {
        let mut accumulator: u32 = 0;

        let top_val = u32::from(in_image[x]);
        accumulator += (radius as u32) * top_val;

        let safe_r = radius.min(height - 1);
        for y in 0..=safe_r {
            accumulator += u32::from(in_image[y * width + x]);
        }
        if radius > safe_r {
            let bottom_val = u32::from(in_image[(height - 1) * width + x]);
            accumulator += ((radius - safe_r) as u32) * bottom_val;
        }

        out_image[x] = T::from_u32(fastdiv_u32(accumulator, m_radius));

        for y in 1..height {
            let leaving = if y <= radius {
                top_val
            } else {
                u32::from(in_image[(y - radius - 1) * width + x])
            };

            let right_y = (y + radius).min(height - 1);
            let entering = u32::from(in_image[right_y * width + x]);

            accumulator += entering;
            accumulator -= leaving;

            out_image[y * width + x] = T::from_u32(fastdiv_u32(accumulator, m_radius));
        }
    }
}

pub(crate) fn box_blur_f32_vertical_inner(
    in_image: &[f32], out_image: &mut [f32], width: usize, height: usize, radius: usize,
) {
    let diameter = (radius * 2) + 1;
    if height <= 1 || diameter <= 1 {
        return;
    }
    let recip = 1.0 / (diameter as f64);

    for x in 0..width {
        let mut accumulator: f64 = 0.0;

        let top_val = f64::from(in_image[x]);
        accumulator += (radius as f64) * top_val;

        let safe_r = radius.min(height - 1);
        for y in 0..=safe_r {
            accumulator += f64::from(in_image[y * width + x]);
        }
        if radius > safe_r {
            let bottom_val = f64::from(in_image[(height - 1) * width + x]);
            accumulator += ((radius - safe_r) as f64) * bottom_val;
        }

        out_image[x] = (accumulator * recip) as f32;

        for y in 1..height {
            let leaving = if y <= radius {
                top_val
            } else {
                f64::from(in_image[(y - radius - 1) * width + x])
            };

            let right_y = (y + radius).min(height - 1);
            let entering = f64::from(in_image[right_y * width + x]);

            accumulator += entering;
            accumulator -= leaving;

            out_image[y * width + x] = (accumulator * recip) as f32;
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::prelude::*;
    use zune_core::colorspace::ColorSpace;

    /// The box blur by its definition: the mean of the `(2r + 1)²` window around
    /// each pixel, with rows and columns past the edges repeating the edge, rounded
    #[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)] // rows of an image fit in isize
    fn reference(pixels: &[u8], width: usize, height: usize, radius: usize) -> Vec<u8> {
        let r = radius as isize;
        let at = |x: isize, y: isize| {
            let x = x.clamp(0, width as isize - 1) as usize;
            let y = y.clamp(0, height as isize - 1) as usize;
            u32::from(pixels[y * width + x])
        };
        let diameter = (2 * radius + 1) as u32;
        let mut out = vec![0; width * height];
        for y in 0..height as isize {
            for x in 0..width as isize {
                // horizontal mean (as the first pass stores it), then vertical
                let row_mean = |yy: isize| (-r..=r).map(|dx| at(x + dx, yy)).sum::<u32>() / diameter;
                out[y as usize * width + x as usize] =
                    ((-r..=r).map(|dy| row_mean(y + dy)).sum::<u32>() / diameter) as u8;
            }
        }
        out
    }

    fn blur(pixels: &[u8], width: usize, height: usize, radius: usize) -> Vec<u8> {
        let mut image = Image::from_u8(pixels, width, height, ColorSpace::Luma);
        BoxBlur::new(radius).execute(&mut image).unwrap();
        image.flatten_to_u8().remove(0)
    }

    #[test]
    fn matches_the_definition_for_any_shape() {
        // a single row and a single column used to come out unblurred or black
        for (width, height) in [(37, 1), (1, 41), (2, 3), (29, 23), (64, 200)] {
            let pixels: Vec<u8> = (0..width * height).map(|i| ((i * 37) % 251) as u8).collect();
            for radius in [3, 5, 9] {
                assert_eq!(
                    blur(&pixels, width, height, radius),
                    reference(&pixels, width, height, radius),
                    "{width}x{height}, radius {radius}"
                );
            }
        }
    }

    #[test]
    #[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
    fn f32_matches_the_definition() {
        // the vertical pass restarts its sums at every strip; in f64 that is exact
        // for these values, so strips cannot show as seams
        let (width, height, radius) = (91, 173, 7_usize);
        let pixels: Vec<f32> =
            (0..width * height).map(|i| ((i * 7919) % 1000) as f32 / 999.0).collect();

        let mut image = Image::from_f32(&pixels, width, height, ColorSpace::Luma);
        BoxBlur::new(radius).execute(&mut image).unwrap();
        let blurred = image.flatten_frames::<f32>().remove(0);

        let r = radius as isize;
        let at = |x: isize, y: isize| {
            let x = x.clamp(0, width as isize - 1) as usize;
            let y = y.clamp(0, height as isize - 1) as usize;
            f64::from(pixels[y * width + x])
        };
        let diameter = f64::from(2 * radius as u32 + 1);
        for y in 0..height as isize {
            for x in 0..width as isize {
                // the horizontal pass stores its means as f32
                let row_mean =
                    |yy: isize| f64::from(((-r..=r).map(|dx| at(x + dx, yy)).sum::<f64>() / diameter) as f32);
                let expected = ((-r..=r).map(|dy| row_mean(y + dy)).sum::<f64>() / diameter) as f32;
                let got = blurred[y as usize * width + x as usize];
                assert!((got - expected).abs() <= 1e-6, "({x}, {y}): {got} vs {expected}");
            }
        }
    }

    #[test]
    fn test_box_blur_alignment_bug_fixed() {
        // A simple 1D test to ensure pixels don't shift left/right
        let width = 5;
        let input: Vec<u8> = vec![10, 20, 30, 40, 50];
        let mut scratch = vec![0; 5];

        box_blur_inner(&input, &mut scratch, width, 1);

        // Expected for r=1, diameter=3:
        // x=0: (10+10+20)/3 = 13.33 -> 13
        // x=1: (10+20+30)/3 = 20.00 -> 20
        // x=2: (20+30+40)/3 = 30.00 -> 30
        // x=3: (30+40+50)/3 = 40.00 -> 40
        // x=4: (40+50+50)/3 = 46.66 -> 46
        assert_eq!(scratch, vec![13, 20, 30, 40, 46]);
    }

    #[test]
    fn test_box_blur_f32_precision() {
        let width = 4;
        let input: Vec<f32> = vec![100.0, 200.0, 300.0, 400.0];
        let mut scratch = vec![0.0; 4];

        box_blur_f32_inner(&input, &mut scratch, width, 1);

        // Allow minor floating point jitter
        assert!((scratch[0] - 133.333).abs() < 0.1);
        assert!((scratch[1] - 200.0).abs() < 0.1);
        assert!((scratch[2] - 300.0).abs() < 0.1);
        assert!((scratch[3] - 366.666).abs() < 0.1);
    }
}

#[cfg(feature = "benchmarks")]
#[cfg(test)]
mod benchmarks {
    extern crate test;
    use super::*;

    #[bench]
    fn bench_box_blur_u16_full(b: &mut test::Bencher) {
        let width = 800;
        let height = 800;
        let radius = 10;
        let dimensions = width * height;
        let mut in_vec = vec![255; dimensions];
        let mut scratch_space = vec![0; dimensions];

        // This tests both horizontal and vertical passes
        b.iter(|| {
            box_blur_u16(&mut in_vec, &mut scratch_space, width, height, radius);
        });
    }

    #[bench]
    fn bench_box_blur_u8_full(b: &mut test::Bencher) {
        let width = 800;
        let height = 800;
        let radius = 10;
        let dimensions = width * height;
        let mut in_vec = vec![255; dimensions];
        let mut scratch_space = vec![0; dimensions];

        b.iter(|| {
            box_blur_u8(&mut in_vec, &mut scratch_space, width, height, radius);
        });
    }

    #[bench]
    fn bench_box_blur_f32_full(b: &mut test::Bencher) {
        let width = 800;
        let height = 800;
        let radius = 10;
        let dimensions = width * height;
        let mut in_vec = vec![1.0; dimensions];
        let mut scratch_space = vec![0.0; dimensions];

        b.iter(|| {
            box_blur_f32(&mut in_vec, &mut scratch_space, width, height, radius);
        });
    }
}
