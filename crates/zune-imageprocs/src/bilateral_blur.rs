/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Bilateral blur by brightness
//!
//! Unlike [`BilateralFilter`](crate::bilateral_filter::BilateralFilter), which compares
//! each channel on its own in a round window, this compares the brightness of whole
//! pixels in a rectangle, so all channels are blurred the same way.

use zune_core::bit_depth::BitType;
use zune_core::colorspace::ColorSpace;
use zune_image::channel_mask::ChannelMask;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::planar_regions::PlanarRegionOut;
use zune_image::traits::{ChannelMaskSupport, OperationColorValues, OperationsTrait};

use crate::macro_utils::for_depth;
use crate::prelude::*;
use crate::traits::NumOps;
use crate::utils::{luma, rgb_positions, Sample, RGB_COLORSPACES};

/// The largest width and height of the window
const MAX_SIZE: usize = 255;

/// Smooth flat areas and keep edges
///
/// Every pixel becomes an average of the pixels in a `width` x `height` window around it.
/// Each is weighted by how near it is (a Gaussian of `spatial_sigma` pixels) and how
/// similar its brightness is (a Gaussian of `intensity_sigma` 8 bit levels). Outside the
/// image, the edge pixels repeat. As the brightness of whole pixels is compared, all
/// channels are blurred the same way.
///
/// # Speed
/// Small windows are summed directly, which costs `width * height` for each pixel. For
/// large windows that would cost more, the image is split into layers of brightness
/// `intensity_sigma` apart. Each is blurred with a separable Gaussian, and every pixel is
/// interpolated from the two layers next to its brightness (Durand and Dorsey's
/// approximation). That costs about `layers * (width + height)` for each pixel. Strips of
/// the image are blurred in parallel.
///
/// # Alpha
/// Alpha doesn't change the weights, and is only blurred if the channel mask names it.
///
/// # Example
/// ```
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::bilateral_blur::BilateralBlur;
///
/// let mut image = Image::fill(100_u8, ColorSpace::RGB, 32, 32);
/// BilateralBlur::new(5, 5).execute(&mut image).unwrap();
/// ```
///
/// # ImageMagick
/// Equivalent to ImageMagick's `-bilateral-blur widthxheight`. Its
/// `+intensity-sigma+spatial-sigma` are [`with_sigmas`](Self::with_sigmas).
/// ImageMagick weighs colors by alpha, which makes them lighter next to transparent pixels.
#[derive(Copy, Clone, Debug)]
pub struct BilateralBlur {
    width: usize,
    height: usize,
    intensity_sigma: f64,
    spatial_sigma: f64,
}

impl BilateralBlur {
    /// A window of `width` x `height` pixels, with the sigmas ImageMagick uses: the diagonal of the
    /// window for brightness, and a quarter of it for distance
    #[must_use]
    pub fn new(width: usize, height: usize) -> BilateralBlur {
        let diagonal = ((width * width + height * height) as f64).sqrt();
        BilateralBlur {
            width,
            height,
            intensity_sigma: diagonal,
            spatial_sigma: 0.25 * diagonal,
        }
    }

    /// Set the sigmas, for brightness in 8 bit levels and for distance in pixels
    #[must_use]
    pub fn with_sigmas(mut self, intensity_sigma: f64, spatial_sigma: f64) -> BilateralBlur {
        self.intensity_sigma = intensity_sigma;
        self.spatial_sigma = spatial_sigma;
        self
    }
}

/// `exp(-x² / 2σ²)`, the constant factor of a Gaussian cancels out
fn gaussian(x: f32, sigma: f32) -> f32 {
    let sigma = sigma.abs().max(1e-6);
    (-(x * x) / (2.0 * sigma * sigma)).exp()
}

/// What every strip needs
struct Tables {
    width: usize,
    height: usize,
    mid_x: usize,
    mid_y: usize,
    /// The distance weights, which are separable: `x[u] * y[v]`
    x: Vec<f32>,
    y: Vec<f32>,
    /// The brightness weight of a difference `d`, at `d + 255`
    range: Vec<f32>,
    intensity_sigma: f32,
    /// Where red, green and blue are among the channels of a strip
    rgb: [usize; 3],
    /// Which channels of a strip to blur, the others are kept
    blur: Vec<bool>,
}

impl Tables {
    /// The brightness of a pixel in 8 bit levels
    #[inline]
    fn brightness<T: Sample>(&self, src: &[&[T]], i: usize, max: f32) -> u8
    where
        f32: From<T>,
    {
        let [r, g, b] = self.rgb.map(|c| f32::from(src[c][i]));
        (luma(r, g, b) / max * 255.0 + 0.5).clamp(0.0, 255.0) as u8
    }
}

/// The rows a strip needs, with the window above and below repeating the edges: the image
/// row of each, and the brightness of every pixel of them
fn strip_brightness<T: Sample>(
    region: &PlanarRegionOut<'_, T>, tables: &Tables, image_height: usize, max: f32,
) -> (Vec<usize>, Vec<u8>)
where
    f32: From<T>,
{
    let width = region.width;
    let rows: Vec<usize> = (0..region.height + tables.height - 1)
        .map(|r| {
            (region.y_offset + r)
                .saturating_sub(tables.mid_y)
                .min(image_height - 1)
        })
        .collect();
    let mut brightness = vec![0_u8; rows.len() * width];
    for (line, &y) in brightness.chunks_exact_mut(width).zip(&rows) {
        for (x, b) in line.iter_mut().enumerate() {
            *b = tables.brightness(region.src_channels, y * width + x, max);
        }
    }
    (rows, brightness)
}

/// Weigh every pixel of the window directly
fn direct<T: Sample + NumOps<T>>(
    region: &mut PlanarRegionOut<'_, T>, tables: &Tables, rows: &[usize], brightness: &[u8],
) where
    f32: From<T>,
{
    let width = region.width;
    let columns: Vec<Vec<usize>> = (0..width)
        .map(|x| {
            (0..tables.width)
                .map(|u| (x + u).saturating_sub(tables.mid_x).min(width - 1))
                .collect()
        })
        .collect();
    let channels = region.src_channels.len();
    let mut sums = vec![0.0_f32; channels];
    for local in 0..region.height {
        for x in 0..width {
            let center = i32::from(brightness[(local + tables.mid_y) * width + x]);
            sums.fill(0.0);
            let mut total = 0.0;
            for (v, &wy) in tables.y.iter().enumerate() {
                let line = &brightness[(local + v) * width..][..width];
                let start = rows[local + v] * width;
                for (&sx, &wx) in columns[x].iter().zip(&tables.x) {
                    let difference = i32::from(line[sx]) - center;
                    let weight = wx * wy * tables.range[(difference + 255) as usize];
                    total += weight;
                    for (c, sum) in sums.iter_mut().enumerate() {
                        if tables.blur[c] {
                            *sum += weight * f32::from(region.src_channels[c][start + sx]);
                        }
                    }
                }
            }
            for (c, sum) in sums.iter().enumerate() {
                if tables.blur[c] {
                    region.dest_channels[c][local * width + x] = T::from_f32(sum / total);
                }
            }
        }
    }
}

/// Durand and Dorsey's layers: for brightness levels `intensity_sigma` apart, blur the
/// weights of each pixel for that level, and the weighted values, with the separable
/// distance weights. Every pixel interpolates the two levels next to its brightness.
fn layered<T: Sample + NumOps<T>>(
    region: &mut PlanarRegionOut<'_, T>, tables: &Tables, rows: &[usize], brightness: &[u8],
    levels: &[usize],
) where
    f32: From<T>,
{
    let width = region.width;
    let spacing = tables.intensity_sigma;
    let blurred: Vec<usize> = (0..region.src_channels.len())
        .filter(|&c| tables.blur[c])
        .collect();
    let halo = rows.len();
    let out_len = region.height * width;
    // horizontally blurred weights, and weighted values of each blurred channel
    let mut weights = vec![0.0_f32; halo * width];
    let mut values = vec![vec![0.0_f32; halo * width]; blurred.len()];
    let mut results = vec![vec![0.0_f32; out_len]; blurred.len()];
    let mut totals = vec![0.0_f32; out_len];
    let column = |x: usize, u: usize| (x + u).saturating_sub(tables.mid_x).min(width - 1);

    for &k in levels {
        let level = k as f32 * spacing;
        let table: Vec<f32> = (0..256)
            .map(|b| gaussian(b as f32 - level, spacing))
            .collect();
        for (r, &y) in rows.iter().enumerate() {
            let line = &brightness[r * width..][..width];
            for x in 0..width {
                let mut w_sum = 0.0;
                for (u, &wx) in tables.x.iter().enumerate() {
                    w_sum += wx * table[usize::from(line[column(x, u)])];
                }
                weights[r * width + x] = w_sum;
                for (n, &c) in blurred.iter().enumerate() {
                    let src = &region.src_channels[c][y * width..][..width];
                    let mut sum = 0.0;
                    for (u, &wx) in tables.x.iter().enumerate() {
                        let sx = column(x, u);
                        sum += wx * table[usize::from(line[sx])] * f32::from(src[sx]);
                    }
                    values[n][r * width + x] = sum;
                }
            }
        }
        for local in 0..region.height {
            for x in 0..width {
                let b = <f32 as From<u8>>::from(brightness[(local + tables.mid_y) * width + x]);
                // how much of this level the pixel takes
                let share = 1.0 - (b / spacing - k as f32).abs();
                if share <= 0.0 {
                    continue;
                }
                let mut w = 0.0;
                for (v, &wy) in tables.y.iter().enumerate() {
                    w += wy * weights[(local + v) * width + x];
                }
                if w <= 0.0 {
                    continue;
                }
                let i = local * width + x;
                totals[i] += share;
                for (n, result) in results.iter_mut().enumerate() {
                    let mut sum = 0.0;
                    for (v, &wy) in tables.y.iter().enumerate() {
                        sum += wy * values[n][(local + v) * width + x];
                    }
                    result[i] += share * sum / w;
                }
            }
        }
    }
    for (n, &c) in blurred.iter().enumerate() {
        let dest = &mut region.dest_channels[c][..out_len];
        for ((d, r), t) in dest.iter_mut().zip(&results[n]).zip(&totals) {
            if *t > 0.0 {
                *d = T::from_f32(r / t);
            }
        }
    }
}

/// Blur a strip the cheaper way
fn blur_region<T: Sample + NumOps<T>>(region: &mut PlanarRegionOut<'_, T>, tables: &Tables)
where
    f32: From<T>,
{
    let width = region.width;
    let Some(first) = region.src_channels.first() else {
        return;
    };
    let image_height = first.len() / width.max(1);
    if width == 0 || image_height == 0 || region.height == 0 {
        return;
    }
    let max = f32::from(T::max_val());
    let (rows, brightness) = strip_brightness(region, tables, image_height, max);

    // the levels next to the brightness of a pixel of the strip
    let spacing = tables.intensity_sigma;
    let mut needed = [false; 257];
    for &b in &brightness[tables.mid_y * width..][..region.height * width] {
        let k = (<f32 as From<u8>>::from(b) / spacing) as usize;
        needed[k.min(256)] = true;
        needed[(k + 1).min(256)] = true;
    }
    let levels: Vec<usize> = (0..257).filter(|&k| needed[k]).collect();

    let blurred = tables.blur.iter().filter(|&&b| b).count() as f32;
    let pixels = (region.height * width) as f32;
    let direct_cost = pixels * (tables.width * tables.height) as f32 * (blurred + 1.0);
    let layered_cost = levels.len() as f32
        * (blurred + 1.0)
        * (rows.len() as f32 * width as f32 * tables.width as f32 + pixels * tables.height as f32);
    if layered_cost < direct_cost {
        layered(region, tables, &rows, &brightness, &levels);
    } else {
        direct(region, tables, &rows, &brightness);
    }
}

impl OperationsTrait for BilateralBlur {
    fn channel_mask_support(&self) -> ChannelMaskSupport {
        ChannelMaskSupport::Native
    }

    fn name(&self) -> &'static str {
        "Bilateral blur"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let (width, height) = (self.width.max(1), self.height.max(1));
        if width > MAX_SIZE || height > MAX_SIZE {
            return Err(ImageErrors::GenericString(format!(
                "the window can be at most {MAX_SIZE}x{MAX_SIZE}"
            )));
        }
        if !(self.intensity_sigma.is_finite() && self.spatial_sigma.is_finite()) {
            return Err(ImageErrors::GenericStr("the sigmas must be finite numbers"));
        }
        let colorspace = image.colorspace();
        let positions = rgb_positions(colorspace).ok_or(ImageErrors::GenericStr(
            "bilateral blur needs gray or RGB images",
        ))?;

        // every strip gets the color channels, for the brightness, and alpha if it is to
        // be blurred; it only writes the channels the mask selects
        let selected = image.masked_channel_indices(true);
        let alpha = colorspace.alpha_position();
        let with_alpha = alpha.is_some_and(|a| selected.contains(&a));
        let channels: Vec<usize> = (0..colorspace.num_components())
            .filter(|&i| with_alpha || Some(i) != alpha)
            .collect();
        let at = |i: usize| channels.iter().position(|&c| c == i).unwrap_or(0);

        let spatial = self.spatial_sigma as f32;
        let (mid_x, mid_y) = (width / 2, height / 2);
        let tables = Tables {
            width,
            height,
            mid_x,
            mid_y,
            x: (0..width)
                .map(|u| gaussian(u as f32 - mid_x as f32, spatial))
                .collect(),
            y: (0..height)
                .map(|v| gaussian(v as f32 - mid_y as f32, spatial))
                .collect(),
            range: (-255..=255)
                .map(|d| gaussian(d as f32, self.intensity_sigma as f32))
                .collect(),
            intensity_sigma: (self.intensity_sigma as f32).clamp(1.0, 255.0),
            rgb: positions.map(at),
            blur: channels.iter().map(|c| selected.contains(c)).collect(),
        };

        let mut dest = image.clone();
        let mask = image.set_channel_mask(ChannelMask::ALL);
        dest.set_channel_mask(ChannelMask::ALL);
        let result = (|| -> Result<(), ImageErrors> {
            for_depth!(image.depth().bit_type(), self.name(), T => {
                image.par_process_regions_out_of_place::<T, _>(&mut dest, !with_alpha, |region| {
                    blur_region(region, &tables);
                })?;
            });
            Ok(())
        })();
        dest.set_channel_mask(mask);
        image.set_channel_mask(mask);
        result?;
        *image = dest;
        Ok(())
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }

    fn supported_colorspaces(&self) -> &'static [ColorSpace] {
        RGB_COLORSPACES
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Any
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_edges() {
        // a hard edge between two flat areas, and a little noise
        let mut pixels: Vec<u8> = (0..20 * 10)
            .map(|i| if i % 20 < 10 { 50 } else { 200 })
            .collect();
        pixels[5 * 20 + 3] = 60;
        let mut image = Image::from_u8(&pixels, 20, 10, ColorSpace::Luma);
        BilateralBlur::new(5, 5).execute(&mut image).unwrap();
        let out = image.channels_ref(false)[0]
            .reinterpret_as::<u8>()
            .unwrap()
            .to_vec();
        assert!(out[5 * 20 + 9] < 60 && out[5 * 20 + 10] > 190, "{out:?}");
        assert!(out[5 * 20 + 3] < 60);
        assert!(BilateralBlur::new(999, 3).execute(&mut image).is_err());
    }
}
