//! Separable resampling, strip by strip
//!
//! Each strip of output rows filters the input rows it needs horizontally, keeps
//! them in a ring of rows, and filters the ring vertically for each output row.
//! Input rows are converted (to linear light, premultiplied) as they are read and
//! output rows converted back as they are written, so no full-size intermediate
//! image is ever made.
//!
//! There are two engines:
//! - [`resample_strip_u8`]: u8 images that have no alpha to premultiply, in 16-bit
//!   fixed point. Samples become 13-bit linear light through a table, rows are
//!   filtered with 16-bit weights and 32-bit sums, and a second table takes the
//!   result back to u8.
//! - [`resample_strip_f32`]: everything else (u8 with alpha, u16, f32), in f32.
//!   u8 goes to linear light through a 256-entry table, u16 and f32 through
//!   [`Curve`].
//!
//! Both are compiled twice, for the baseline and for AVX2 (see `simd_fn`), and the
//! dot products run in fixed chunks of taps, padded with zero weights, so the
//! compiler can vectorize them.
use crate::prelude::*;
use crate::resize::ResizeMethod;
use crate::simd_fn;
use crate::transfer_curve::curve::Curve;
use crate::transfer_curve::TransferFunction;
use zune_core::colorspace::ColorSpace;
use zune_image::channel::ChannelErrors;
use zune_image::frame::Frame;
use zune_image::image::Image;
use zune_image::planar_regions::PlanarRegionMut;

/// Horizontal kernels are padded with zero weights to a multiple of this many taps
const TAP_CHUNK: usize = 8;

/// Fractional bits of the u8 engine's samples: 13-bit linear light, `0..=WORK_MAX`
pub(crate) const WORK_BITS: u32 = 13;
pub(crate) const WORK_MAX: i32 = (1 << WORK_BITS) - 1;
/// Extra bits the u8 engine keeps between the horizontal and vertical passes
const GUARD_BITS: u32 = 1;

fn get_kernel_fn_and_radius(method: ResizeMethod) -> (fn(f32) -> f32, i32) {
    match method {
        ResizeMethod::Lanczos3 => (lanczos_kernel::<3>, 3),
        ResizeMethod::Lanczos2 => (lanczos_kernel::<2>, 2),
        ResizeMethod::Bicubic | ResizeMethod::Mitchell => {
            (|x| bicubic_kernel(x, 1.0 / 3.0, 1.0 / 3.0), 2)
        }
        ResizeMethod::CatmullRom => (|x| bicubic_kernel(x, 0.0, 0.5), 2),
        ResizeMethod::BSpline => (|x| bicubic_kernel(x, 1.0, 0.0), 2),
        ResizeMethod::Hermite => (|x| bicubic_kernel(x, 0.0, 0.0), 2),
        ResizeMethod::Sinc => (sinc_kernel::<3>, 3),
        ResizeMethod::Bilinear => (bilinear_kernel, 1),
        // nearest is handled separately, a box is the closest kernel
        ResizeMethod::Box | ResizeMethod::Nearest => (box_kernel, 1),
    }
}

/// The kernels that resample one axis: one kernel per output sample
pub(crate) struct AxisKernels {
    /// First input sample each kernel reads
    starts: Vec<usize>,
    /// Taps of each kernel, without padding
    counts: Vec<usize>,
    /// Weights per kernel in `weights` and `weights_i16`: `max_taps` rounded up
    /// to [`TAP_CHUNK`], zero past each kernel's own taps
    stride: usize,
    /// The most taps of any kernel
    max_taps: usize,
    weights: Vec<f32>,
    weights_i16: Vec<i16>,
    /// Fractional bits of `weights_i16`
    precision: u32,
}

impl AxisKernels {
    /// Kernels that resample `in_size` samples to `out_size`, or `None` when the
    /// size does not change: an axis that keeps its size is not filtered, even by
    /// kernels such as Mitchell that would blur it
    #[allow(clippy::cast_possible_wrap, clippy::cast_sign_loss)]
    pub fn new(in_size: usize, out_size: usize, method: ResizeMethod) -> Option<AxisKernels> {
        if in_size == out_size || in_size == 0 || out_size == 0 {
            return None;
        }
        let (kernel_fn, a) = get_kernel_fn_and_radius(method);
        let ratio = in_size as f32 / out_size as f32;
        // When downscaling the kernel widens to cover the input pixels of one
        // output pixel; when upscaling it keeps its size
        let scale = ratio.max(1.0_f32);
        let scaled_a = (a as f32 * scale).ceil() as i32;
        let in_size_i32 = in_size as i32;

        let mut kernels: Vec<(usize, Vec<f32>)> = Vec::with_capacity(out_size);
        for out_pos in 0..out_size {
            // centre of the output pixel in input space
            let src_pos = (out_pos as f32 + 0.5) * ratio - 0.5;
            let center = src_pos.floor() as i32;
            let start = (-scaled_a + 1).max(-center);
            let end = scaled_a.min(in_size_i32 - center - 1);

            let mut first = (center + start) as usize;
            let mut weights: Vec<f32> = (start..=end)
                .map(|delta| kernel_fn(((center + delta) as f32 - src_pos) / scale))
                .collect();
            // taps without weight at either end cost time and do nothing
            while weights.len() > 1 && weights.last().is_some_and(|w| w.abs() < 1e-7) {
                weights.pop();
            }
            let lead = weights
                .iter()
                .take_while(|w| w.abs() < 1e-7)
                .count()
                .min(weights.len().saturating_sub(1));
            weights.drain(..lead);
            first += lead;

            let sum: f32 = weights.iter().sum();
            if sum.abs() > 1e-10 {
                let inv = 1.0 / sum;
                for w in &mut weights {
                    *w *= inv;
                }
            }
            kernels.push((first, weights));
        }

        let max_taps = kernels.iter().map(|(_, w)| w.len()).max().unwrap_or(1);
        let stride = max_taps.div_ceil(TAP_CHUNK) * TAP_CHUNK;

        // the most fractional bits that keep every weight in an i16, and every sum
        // of a kernel over i16 samples in an i32
        let max_weight = kernels
            .iter()
            .flat_map(|(_, w)| w.iter())
            .fold(0.0_f32, |m, w| m.max(w.abs()));
        let max_abs_sum = kernels
            .iter()
            .map(|(_, w)| w.iter().map(|w| w.abs()).sum::<f32>())
            .fold(0.0_f32, f32::max);
        let mut precision = 0;
        while precision < 24 {
            let next = (1_u32 << (precision + 1)) as f32;
            if (max_weight * next).round() > 32767.0
                || max_abs_sum * next * 32767.0 > i32::MAX as f32
            {
                break;
            }
            precision += 1;
        }

        let mut starts = Vec::with_capacity(out_size);
        let mut counts = Vec::with_capacity(out_size);
        let mut weights = vec![0.0_f32; out_size * stride];
        let mut weights_i16 = vec![0_i16; out_size * stride];
        for (i, (first, w)) in kernels.iter().enumerate() {
            starts.push(*first);
            counts.push(w.len());
            weights[i * stride..i * stride + w.len()].copy_from_slice(w);

            let fixed = &mut weights_i16[i * stride..i * stride + w.len()];
            let one = 1_i32 << precision;
            let mut sum = 0_i32;
            for (q, &w) in fixed.iter_mut().zip(w) {
                *q = (w * one as f32).round() as i16;
                sum += i32::from(*q);
            }
            // rounding drift goes on the largest tap, so flat areas keep their value
            if let Some(largest) = fixed.iter_mut().max_by_key(|q| q.unsigned_abs()) {
                *largest = (i32::from(*largest) + one - sum)
                    .clamp(i32::from(i16::MIN), i32::from(i16::MAX))
                    as i16;
            }
        }
        Some(AxisKernels {
            starts,
            counts,
            stride,
            max_taps,
            weights,
            weights_i16,
            precision,
        })
    }
}

// ============================================================================
// u8 engine, 16-bit fixed point
// ============================================================================

/// Tables taking u8 samples to the u8 engine's 13-bit samples and back
pub(crate) struct U8Tables {
    /// u8 -> linear light, `0..=WORK_MAX`
    linear_in: [i16; 256],
    /// u8 -> `0..=WORK_MAX`, no curve (alpha, images already linear)
    plain_in: [i16; 256],
    /// linear light -> gamma encoded u8, `WORK_MAX + 1` entries
    linear_out: Vec<u8>,
    /// `0..=WORK_MAX` -> u8, no curve
    plain_out: Vec<u8>,
}

impl U8Tables {
    pub fn new(function: TransferFunction) -> U8Tables {
        let max = WORK_MAX as f32;
        let mut linear_in = [0_i16; 256];
        let mut plain_in = [0_i16; 256];
        for i in 0..256 {
            let v = i as f32 / 255.0;
            linear_in[i] = (function.linearize(v).clamp(0.0, 1.0) * max).round() as i16;
            plain_in[i] = (v * max).round() as i16;
        }
        let linear_out = (0..=WORK_MAX)
            .map(|i| (function.gamma(i as f32 / max).clamp(0.0, 1.0) * 255.0).round() as u8)
            .collect();
        let plain_out = (0..=WORK_MAX)
            .map(|i| (i as f32 / max * 255.0).round() as u8)
            .collect();
        U8Tables {
            linear_in,
            plain_in,
            linear_out,
            plain_out,
        }
    }
}

/// How the u8 engine resamples one frame
pub(crate) struct U8Plan<'a> {
    pub horizontal: Option<&'a AxisKernels>,
    pub vertical: Option<&'a AxisKernels>,
    pub in_width: usize,
    /// For each channel: `true` to go through linear light, `false` for alpha and
    /// images that are linear already
    pub linearize: Vec<bool>,
    pub tables: &'a U8Tables,
}

simd_fn!(
    fn resample_strip_u8_dispatch(
        region: &mut PlanarRegionMut<'_, u8>, src: &[&[u8]], plan: &U8Plan<'_>,
    ) {
        resample_strip_u8(region, src, plan);
    }
);

/// Resample one strip of output rows of a u8 image, see the [module docs](self)
#[inline(always)]
pub(crate) fn resample_strip_u8(
    region: &mut PlanarRegionMut<'_, u8>, src: &[&[u8]], plan: &U8Plan<'_>,
) {
    let channels = src.len();
    let (in_w, out_w) = (plan.in_width, region.width);
    let row_len = in_w + plan.horizontal.map_or(0, |k| k.stride);
    let slots = plan.vertical.map_or(1, |k| k.max_taps);

    let mut row = vec![0_i16; row_len];
    // horizontally filtered rows, `slots` rows per channel, row `y` in slot `y % slots`
    let mut ring = vec![0_i16; channels * slots * out_w];
    let mut ring_rows = vec![usize::MAX; slots];
    let mut acc = vec![0_i32; out_w];

    for local_y in 0..region.height {
        let y = region.y_offset + local_y;
        let (first, taps) = plan.vertical.map_or((y, 1), |k| (k.starts[y], k.counts[y]));

        for in_y in first..first + taps {
            let slot = in_y % slots;
            if ring_rows[slot] == in_y {
                continue;
            }
            ring_rows[slot] = in_y;
            for c in 0..channels {
                let table =
                    if plan.linearize[c] { &plan.tables.linear_in } else { &plan.tables.plain_in };
                for (w, &s) in row.iter_mut().zip(&src[c][in_y * in_w..(in_y + 1) * in_w]) {
                    *w = table[usize::from(s)];
                }
                let dest = &mut ring[(c * slots + slot) * out_w..(c * slots + slot + 1) * out_w];
                match plan.horizontal {
                    Some(k) => horizontal_i16(&row, k, dest),
                    None => {
                        for (d, &s) in dest.iter_mut().zip(&row) {
                            *d = s << GUARD_BITS;
                        }
                    }
                }
            }
        }

        for c in 0..channels {
            let table =
                if plan.linearize[c] { &plan.tables.linear_out } else { &plan.tables.plain_out };
            let out_row = &mut region.channels[c][local_y * out_w..(local_y + 1) * out_w];
            if let Some(k) = plan.vertical {
                {
                    acc.fill(0);
                    let weights = &k.weights_i16[y * k.stride..y * k.stride + taps];
                    let ring_row = |i: usize| {
                        let slot = (first + i) % slots;
                        &ring[(c * slots + slot) * out_w..(c * slots + slot + 1) * out_w]
                    };
                    // two rows at a time, an odd last row paired with a zero weight
                    for i in (0..taps).step_by(2) {
                        let (w1, r1) = if i + 1 < taps {
                            (weights[i + 1], ring_row(i + 1))
                        } else {
                            (0, ring_row(i))
                        };
                        accumulate_rows_i16(&mut acc, ring_row(i), r1, weights[i], w1);
                    }
                    let shift = k.precision + GUARD_BITS;
                    let round = 1_i32 << (shift - 1);
                    for (o, &a) in out_row.iter_mut().zip(&acc) {
                        *o = table[((a + round) >> shift).clamp(0, WORK_MAX) as usize];
                    }
                }
            } else {
                let ring_row = &ring[c * out_w..(c + 1) * out_w];
                let round = 1_i16 << (GUARD_BITS - 1);
                for (o, &v) in out_row.iter_mut().zip(ring_row) {
                    *o = table[(i32::from(v.saturating_add(round)) >> GUARD_BITS).clamp(0, WORK_MAX)
                        as usize];
                }
            }
        }
    }
}

/// Filter one row horizontally: `row` holds 13-bit samples and is padded with
/// at least `kernels.stride` samples past the image, the results keep
/// [`GUARD_BITS`] more bits
#[inline(always)]
fn horizontal_i16(row: &[i16], kernels: &AxisKernels, out: &mut [i16]) {
    let stride = kernels.stride;
    let shift = kernels.precision - GUARD_BITS;
    let round = 1_i32 << (shift - 1);
    for (x, o) in out.iter_mut().enumerate() {
        let start = kernels.starts[x];
        let samples = &row[start..start + stride];
        let weights = &kernels.weights_i16[x * stride..(x + 1) * stride];
        let sum = dot_i16(samples, weights);
        *o = ((sum + round) >> shift).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
    }
}

/// `Σ samples[i] * weights[i]`; `weights` is a whole number of [`TAP_CHUNK`]s
/// and `samples` at least as long
#[inline(always)]
fn dot_i16(samples: &[i16], weights: &[i16]) -> i32 {
    #[cfg(all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "sse2"
    ))]
    {
        x86::dot_i16(samples, weights)
    }
    #[cfg(not(all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "sse2"
    )))]
    {
        dot_i16_portable(samples, weights)
    }
}

/// [`dot_i16`] for any target, in lanes the compiler can vectorize
#[allow(dead_code)]
#[inline(always)]
fn dot_i16_portable(samples: &[i16], weights: &[i16]) -> i32 {
    let mut lanes = [0_i32; TAP_CHUNK];
    for (s, w) in samples
        .chunks_exact(TAP_CHUNK)
        .zip(weights.chunks_exact(TAP_CHUNK))
    {
        for l in 0..TAP_CHUNK {
            lanes[l] += i32::from(s[l]) * i32::from(w[l]);
        }
    }
    lanes.iter().sum()
}

/// `acc[x] += r0[x] * w0 + r1[x] * w1`
#[inline(always)]
fn accumulate_rows_i16(acc: &mut [i32], r0: &[i16], r1: &[i16], w0: i16, w1: i16) {
    #[cfg(all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "sse2"
    ))]
    {
        x86::accumulate_rows_i16(acc, r0, r1, w0, w1);
    }
    #[cfg(not(all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "sse2"
    )))]
    {
        accumulate_rows_i16_portable(acc, r0, r1, w0, w1);
    }
}

/// [`accumulate_rows_i16`] for any target
#[allow(dead_code)]
#[inline(always)]
fn accumulate_rows_i16_portable(acc: &mut [i32], r0: &[i16], r1: &[i16], w0: i16, w1: i16) {
    for ((a, &v0), &v1) in acc.iter_mut().zip(r0).zip(r1) {
        *a += i32::from(v0) * i32::from(w0) + i32::from(v1) * i32::from(w1);
    }
}

/// SSE2's `pmaddwd` multiplies pairs of i16 and adds each pair into an i32, the
/// exact shape of a 16-bit dot product; compilers do not find it on their own.
/// SSE2 is part of x86-64, so there is no run time check.
#[cfg(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "sse2"
))]
mod x86 {
    #[cfg(target_arch = "x86")]
    use core::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::*;

    #[inline(always)]
    pub(super) fn dot_i16(samples: &[i16], weights: &[i16]) -> i32 {
        // SAFETY: SSE2 is enabled at compile time (see the cfg on this module), and
        // every load reads one chunk of exactly 8 i16
        unsafe {
            let mut acc = _mm_setzero_si128();
            for (s, w) in samples.chunks_exact(8).zip(weights.chunks_exact(8)) {
                let s = _mm_loadu_si128(s.as_ptr().cast());
                let w = _mm_loadu_si128(w.as_ptr().cast());
                acc = _mm_add_epi32(acc, _mm_madd_epi16(s, w));
            }
            let acc = _mm_add_epi32(acc, _mm_shuffle_epi32::<0b0100_1110>(acc));
            let acc = _mm_add_epi32(acc, _mm_shuffle_epi32::<0b1011_0001>(acc));
            _mm_cvtsi128_si32(acc)
        }
    }

    // the loads and stores are unaligned (`loadu`, `storeu`)
    #[allow(clippy::cast_ptr_alignment)]
    #[inline(always)]
    pub(super) fn accumulate_rows_i16(acc: &mut [i32], r0: &[i16], r1: &[i16], w0: i16, w1: i16) {
        let len = acc.len().min(r0.len()).min(r1.len());
        let (acc, acc_tail) = acc[..len].split_at_mut(len - len % 8);
        // SAFETY: SSE2 is enabled at compile time; each load and store covers one
        // chunk of exactly 8 i16 or 4 i32
        unsafe {
            // (w0, w1) in every pair of i16 lanes
            let weights = _mm_set1_epi32(i32::from(w0 as u16) | (i32::from(w1 as u16) << 16));
            for ((a, s0), s1) in acc
                .chunks_exact_mut(8)
                .zip(r0.chunks_exact(8))
                .zip(r1.chunks_exact(8))
            {
                let v0 = _mm_loadu_si128(s0.as_ptr().cast());
                let v1 = _mm_loadu_si128(s1.as_ptr().cast());
                // interleave the rows: (r0[x], r1[x]) pairs, then one pmaddwd per 4 x
                let lo = _mm_madd_epi16(_mm_unpacklo_epi16(v0, v1), weights);
                let hi = _mm_madd_epi16(_mm_unpackhi_epi16(v0, v1), weights);
                let (a_lo, a_hi) = a.split_at_mut(4);
                let p_lo = a_lo.as_mut_ptr().cast::<__m128i>();
                let p_hi = a_hi.as_mut_ptr().cast::<__m128i>();
                _mm_storeu_si128(p_lo, _mm_add_epi32(_mm_loadu_si128(p_lo), lo));
                _mm_storeu_si128(p_hi, _mm_add_epi32(_mm_loadu_si128(p_hi), hi));
            }
        }
        let done = len - acc_tail.len();
        for ((a, &v0), &v1) in acc_tail.iter_mut().zip(&r0[done..len]).zip(&r1[done..len]) {
            *a += i32::from(v0) * i32::from(w0) + i32::from(v1) * i32::from(w1);
        }
    }
}

// ============================================================================
// f32 engine
// ============================================================================

/// How the f32 engine reads one channel
pub(crate) struct Load<'a> {
    /// u8 sample -> f32, with the curve already applied
    pub u8_table: &'a [f32; 256],
    /// u16 sample -> linear light, for large images (one load instead of a
    /// curve evaluation); otherwise `curve` is used
    pub u16_table: Option<&'a [f32]>,
    /// For u16 and f32 samples: the curve to linear light, if any
    pub curve: Option<&'a Curve>,
}

/// A sample type the f32 engine reads and writes
pub(crate) trait ResampleSample: zune_image::channel::Pod + Default + Send + Sync {
    /// One row to f32, `0.0..=1.0` for integers
    fn load(src: &[Self], dst: &mut [f32], load: &Load<'_>);
    /// One row back, through `curve` (to gamma) if given
    fn store(src: &[f32], dst: &mut [Self], curve: Option<&Curve>);
    /// [`Image::par_process_frame_regions`] for this type, over all channels
    ///
    /// Its bound on the sample type includes `bytemuck::Pod`; called on a
    /// concrete type no bound has to be named, so this crate does not need
    /// bytemuck
    fn par_process_frame_regions<F>(
        frame: &mut Frame, width: usize, height: usize, colorspace: ColorSpace, op: F,
    ) -> Result<(), ChannelErrors>
    where
        F: Fn(&mut PlanarRegionMut<'_, Self>) + Send + Sync;
}

impl ResampleSample for u8 {
    fn par_process_frame_regions<F>(
        frame: &mut Frame, width: usize, height: usize, colorspace: ColorSpace, op: F,
    ) -> Result<(), ChannelErrors>
    where
        F: Fn(&mut PlanarRegionMut<'_, u8>) + Send + Sync,
    {
        Image::par_process_frame_regions::<u8, _>(frame, width, height, colorspace, false, op)
    }
    #[inline(always)]
    fn load(src: &[u8], dst: &mut [f32], load: &Load<'_>) {
        for (d, &s) in dst.iter_mut().zip(src) {
            *d = load.u8_table[usize::from(s)];
        }
    }
    #[inline(always)]
    fn store(src: &[f32], dst: &mut [u8], curve: Option<&Curve>) {
        match curve {
            Some(curve) => {
                for (d, &s) in dst.iter_mut().zip(src) {
                    *d = (curve.eval(s) * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                }
            }
            None => {
                for (d, &s) in dst.iter_mut().zip(src) {
                    *d = (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}

impl ResampleSample for u16 {
    fn par_process_frame_regions<F>(
        frame: &mut Frame, width: usize, height: usize, colorspace: ColorSpace, op: F,
    ) -> Result<(), ChannelErrors>
    where
        F: Fn(&mut PlanarRegionMut<'_, u16>) + Send + Sync,
    {
        Image::par_process_frame_regions::<u16, _>(frame, width, height, colorspace, false, op)
    }
    #[inline(always)]
    fn load(src: &[u16], dst: &mut [f32], load: &Load<'_>) {
        const SCALE: f32 = 1.0 / 65535.0;
        if let Some(table) = load.u16_table {
            for (d, &s) in dst.iter_mut().zip(src) {
                *d = table[usize::from(s)];
            }
            return;
        }
        match load.curve {
            Some(curve) => {
                for (d, &s) in dst.iter_mut().zip(src) {
                    *d = curve.eval(f32::from(s) * SCALE);
                }
            }
            None => {
                for (d, &s) in dst.iter_mut().zip(src) {
                    *d = f32::from(s) * SCALE;
                }
            }
        }
    }
    #[inline(always)]
    fn store(src: &[f32], dst: &mut [u16], curve: Option<&Curve>) {
        match curve {
            Some(curve) => {
                for (d, &s) in dst.iter_mut().zip(src) {
                    *d = (curve.eval(s) * 65535.0 + 0.5).clamp(0.0, 65535.0) as u16;
                }
            }
            None => {
                for (d, &s) in dst.iter_mut().zip(src) {
                    *d = (s * 65535.0 + 0.5).clamp(0.0, 65535.0) as u16;
                }
            }
        }
    }
}

impl ResampleSample for f32 {
    fn par_process_frame_regions<F>(
        frame: &mut Frame, width: usize, height: usize, colorspace: ColorSpace, op: F,
    ) -> Result<(), ChannelErrors>
    where
        F: Fn(&mut PlanarRegionMut<'_, f32>) + Send + Sync,
    {
        Image::par_process_frame_regions::<f32, _>(frame, width, height, colorspace, false, op)
    }
    #[inline(always)]
    fn load(src: &[f32], dst: &mut [f32], load: &Load<'_>) {
        match load.curve {
            Some(curve) => {
                for (d, &s) in dst.iter_mut().zip(src) {
                    *d = curve.eval(s);
                }
            }
            None => dst[..src.len()].copy_from_slice(src),
        }
    }
    #[inline(always)]
    fn store(src: &[f32], dst: &mut [f32], curve: Option<&Curve>) {
        match curve {
            Some(curve) => {
                for (d, &s) in dst.iter_mut().zip(src) {
                    *d = curve.eval(s);
                }
            }
            None => dst.copy_from_slice(&src[..dst.len()]),
        }
    }
}

/// How the f32 engine resamples one frame
pub(crate) struct F32Plan<'a> {
    pub horizontal: Option<&'a AxisKernels>,
    pub vertical: Option<&'a AxisKernels>,
    pub in_width: usize,
    /// How to read each channel
    pub load: Vec<Load<'a>>,
    /// How to write each channel: the curve back to gamma, if any
    pub store: Vec<Option<&'a Curve>>,
    /// The alpha channel, when colors are premultiplied after reading and
    /// un-premultiplied before writing
    pub premultiply: Option<usize>,
}

// one per sample type: `simd_fn` takes no bounds on generic parameters
simd_fn!(
    fn resample_strip_f32_u8(
        region: &mut PlanarRegionMut<'_, u8>, src: &[&[u8]], plan: &F32Plan<'_>,
    ) {
        resample_strip_f32(region, src, plan);
    }
);
simd_fn!(
    fn resample_strip_f32_u16(
        region: &mut PlanarRegionMut<'_, u16>, src: &[&[u16]], plan: &F32Plan<'_>,
    ) {
        resample_strip_f32(region, src, plan);
    }
);
simd_fn!(
    fn resample_strip_f32_f32(
        region: &mut PlanarRegionMut<'_, f32>, src: &[&[f32]], plan: &F32Plan<'_>,
    ) {
        resample_strip_f32(region, src, plan);
    }
);

/// Resample one strip of output rows in f32, see the [module docs](self)
#[inline(always)]
pub(crate) fn resample_strip_f32<T: ResampleSample>(
    region: &mut PlanarRegionMut<'_, T>, src: &[&[T]], plan: &F32Plan<'_>,
) {
    let channels = src.len();
    let (in_w, out_w) = (plan.in_width, region.width);
    let row_len = in_w + plan.horizontal.map_or(0, |k| k.stride);
    let slots = plan.vertical.map_or(1, |k| k.max_taps);

    let mut rows = vec![0.0_f32; channels * row_len];
    let mut alpha = vec![0.0_f32; in_w.max(out_w)];
    let mut ring = vec![0.0_f32; channels * slots * out_w];
    let mut ring_rows = vec![usize::MAX; slots];
    let mut acc = vec![0.0_f32; channels * out_w];

    for local_y in 0..region.height {
        let y = region.y_offset + local_y;
        let (first, taps) = plan.vertical.map_or((y, 1), |k| (k.starts[y], k.counts[y]));

        for in_y in first..first + taps {
            let slot = in_y % slots;
            if ring_rows[slot] == in_y {
                continue;
            }
            ring_rows[slot] = in_y;
            for c in 0..channels {
                let row = &mut rows[c * row_len..c * row_len + in_w];
                T::load(&src[c][in_y * in_w..(in_y + 1) * in_w], row, &plan.load[c]);
            }
            if let Some(a) = plan.premultiply {
                alpha[..in_w].copy_from_slice(&rows[a * row_len..a * row_len + in_w]);
                for c in (0..channels).filter(|&c| c != a) {
                    let row = &mut rows[c * row_len..c * row_len + in_w];
                    for (v, &al) in row.iter_mut().zip(&alpha[..in_w]) {
                        *v *= al;
                    }
                }
            }
            for c in 0..channels {
                let row = &rows[c * row_len..(c + 1) * row_len];
                let dest = &mut ring[(c * slots + slot) * out_w..(c * slots + slot + 1) * out_w];
                match plan.horizontal {
                    Some(k) if k.max_taps > 4 => horizontal_f32::<8>(row, k, dest),
                    Some(k) => horizontal_f32::<4>(row, k, dest),
                    None => dest.copy_from_slice(&row[..out_w]),
                }
            }
        }

        for c in 0..channels {
            let out = &mut acc[c * out_w..(c + 1) * out_w];
            match plan.vertical {
                Some(k) => {
                    out.fill(0.0);
                    let weights = &k.weights[y * k.stride..y * k.stride + taps];
                    for (i, &w) in weights.iter().enumerate() {
                        let slot = (first + i) % slots;
                        let ring_row =
                            &ring[(c * slots + slot) * out_w..(c * slots + slot + 1) * out_w];
                        for (o, &v) in out.iter_mut().zip(ring_row) {
                            *o += v * w;
                        }
                    }
                }
                None => out.copy_from_slice(&ring[c * out_w..(c + 1) * out_w]),
            }
        }
        if let Some(a) = plan.premultiply {
            alpha[..out_w].copy_from_slice(&acc[a * out_w..(a + 1) * out_w]);
            for c in (0..channels).filter(|&c| c != a) {
                for (v, &al) in acc[c * out_w..(c + 1) * out_w]
                    .iter_mut()
                    .zip(&alpha[..out_w])
                {
                    // where alpha is zero the color is undefined, zero it
                    *v = if al == 0.0 { 0.0 } else { *v / al };
                }
            }
        }
        for c in 0..channels {
            T::store(
                &acc[c * out_w..(c + 1) * out_w],
                &mut region.channels[c][local_y * out_w..(local_y + 1) * out_w],
                plan.store[c],
            );
        }
    }
}

/// Filter one row horizontally in chunks of `N` taps; `row` is padded with at
/// least `kernels.stride` samples past the image
#[inline(always)]
fn horizontal_f32<const N: usize>(row: &[f32], kernels: &AxisKernels, out: &mut [f32]) {
    let stride = kernels.stride;
    // `stride` is a multiple of 8, so of N too; no need to run past max_taps
    let len = kernels.max_taps.div_ceil(N) * N;
    for (x, o) in out.iter_mut().enumerate() {
        let start = kernels.starts[x];
        let samples = &row[start..start + len];
        let weights = &kernels.weights[x * stride..x * stride + len];
        let mut lanes = [0.0_f32; N];
        for (s, w) in samples.chunks_exact(N).zip(weights.chunks_exact(N)) {
            for l in 0..N {
                lanes[l] += s[l] * w[l];
            }
        }
        *o = lanes.iter().sum();
    }
}

// ============================================================================
// Kernel functions
// ============================================================================

/// Lanczos kernel with lobed parameter A.
#[inline]
fn lanczos_kernel<const A: i32>(x: f32) -> f32 {
    let x = x.abs();
    if x < 1e-6 {
        return 1.0;
    }
    let a = A as f32;
    if x < a {
        let pi_x = core::f32::consts::PI * x;
        let pi_x_a = pi_x / a;
        (pi_x.sin() / pi_x) * (pi_x_a.sin() / pi_x_a)
    } else {
        0.0
    }
}

/// Mitchell-Netravali bicubic family.
/// B=1/3, C=1/3 → Mitchell  |  B=0, C=1/2 → Catmull-Rom
/// B=1,   C=0   → B-Spline  |  B=0, C=0   → Hermite
#[inline]
fn bicubic_kernel(x: f32, b: f32, c: f32) -> f32 {
    let x = x.abs();
    if x < 1.0 {
        let x2 = x * x;
        let x3 = x2 * x;
        ((12.0 - 9.0 * b - 6.0 * c) * x3 + (-18.0 + 12.0 * b + 6.0 * c) * x2 + (6.0 - 2.0 * b))
            / 6.0
    } else if x < 2.0 {
        let x2 = x * x;
        let x3 = x2 * x;
        ((-b - 6.0 * c) * x3
            + (6.0 * b + 30.0 * c) * x2
            + (-12.0 * b - 48.0 * c) * x
            + (8.0 * b + 24.0 * c))
            / 6.0
    } else {
        0.0
    }
}

/// Sinc kernel with window radius A.
#[inline]
fn sinc_kernel<const A: i32>(x: f32) -> f32 {
    let x = x.abs();
    if x < 1e-6 {
        return 1.0;
    }
    let a = A as f32;
    if x < a {
        let pi_x = core::f32::consts::PI * x;
        pi_x.sin() / pi_x
    } else {
        0.0
    }
}

/// Box kernel, covering half a pixel either side of the center
#[inline]
fn box_kernel(x: f32) -> f32 {
    if (-0.5..0.5).contains(&x) {
        1.0
    } else {
        0.0
    }
}

/// Bilinear (triangle) kernel.
#[inline]
fn bilinear_kernel(x: f32) -> f32 {
    let x = x.abs();
    if x < 1.0 {
        1.0 - x
    } else {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::resize::{Resize, ResizeDimensions};
    use crate::FilterExt;
    use zune_core::colorspace::{ColorCharacteristics, ColorSpace};
    use zune_image::image::Image;
    use zune_image::traits::OperationsTrait;

    const METHODS: [ResizeMethod; 10] = [
        ResizeMethod::Lanczos3,
        ResizeMethod::Lanczos2,
        ResizeMethod::Bicubic,
        ResizeMethod::CatmullRom,
        ResizeMethod::Mitchell,
        ResizeMethod::BSpline,
        ResizeMethod::Hermite,
        ResizeMethod::Sinc,
        ResizeMethod::Bilinear,
        ResizeMethod::Box,
    ];

    #[test]
    fn test_simple_decode() {
        let img = Image::fill(128_u8, ColorSpace::RGB, 1000, 1000);
        img.resize(ResizeDimensions::Percentage(50, 50), ResizeMethod::Lanczos3)
            .unwrap();
    }

    #[test]
    fn fixed_point_weights_sum_to_one() {
        for method in METHODS {
            for (i, o) in [(1000, 99), (99, 1000), (7, 3), (3, 7), (2, 1), (1, 5)] {
                let k = AxisKernels::new(i, o, method).unwrap();
                assert!(
                    k.precision > GUARD_BITS,
                    "{method:?} {i}->{o}: {}",
                    k.precision
                );
                for x in 0..o {
                    let w = &k.weights_i16[x * k.stride..(x + 1) * k.stride];
                    let sum: i32 = w.iter().map(|&w| i32::from(w)).sum();
                    assert_eq!(sum, 1 << k.precision, "{method:?} {i}->{o} kernel {x}");
                    // reads stay inside the input
                    assert!(k.starts[x] + k.counts[x] <= i);
                }
            }
        }
    }

    #[test]
    fn flat_images_stay_flat() {
        for method in METHODS {
            for cs in [
                ColorSpace::RGB,
                ColorSpace::RGBA,
                ColorSpace::LumaA,
                ColorSpace::ARGB,
            ] {
                for (w, h) in [(37, 23), (5, 80), (91, 91), (1, 9)] {
                    let n = cs.num_components();
                    let img = Image::fill(173_u8, cs, 41, 29)
                        .resize(ResizeDimensions::Exact(w, h), method)
                        .unwrap();
                    assert!(
                        img.flatten_to_u8()[0].iter().all(|&v| v == 173),
                        "{method:?} {cs:?} u8 {w}x{h}"
                    );

                    let img = Image::fill(40_000_u16, cs, 41, 29)
                        .resize(ResizeDimensions::Exact(w, h), method)
                        .unwrap();
                    assert!(
                        img.flatten_to_u16()[0]
                            .iter()
                            .all(|&v| v.abs_diff(40_000) <= 1),
                        "{method:?} {cs:?} u16 {w}x{h}"
                    );

                    let img = Image::fill(0.25_f32, cs, 41, 29)
                        .resize(ResizeDimensions::Exact(w, h), method)
                        .unwrap();
                    let px = img.flatten_frames::<f32>().remove(0);
                    assert_eq!(px.len(), w * h * n);
                    assert!(
                        px.iter().all(|&v| (v - 0.25).abs() < 1e-5),
                        "{method:?} {cs:?} f32 {w}x{h}"
                    );
                }
            }
        }
    }

    #[test]
    fn an_axis_that_keeps_its_size_is_not_filtered() {
        // rows alternate 0 and 255: a width-only resize must keep them, even with
        // kernels that blur at scale 1 (Mitchell, B-spline)
        let (w, h) = (64, 16);
        let px: Vec<u8> = (0..w * h)
            .map(|i| if (i / w) % 2 == 0 { 0 } else { 255 })
            .collect();
        for method in METHODS {
            for depth in 0..3 {
                let img = match depth {
                    0 => Image::from_u8(&px, w, h, ColorSpace::Luma),
                    1 => Image::from_u16(
                        &px.iter().map(|&v| u16::from(v) * 257).collect::<Vec<_>>(),
                        w,
                        h,
                        ColorSpace::Luma,
                    ),
                    _ => Image::from_f32(
                        &px.iter().map(|&v| f32::from(v) / 255.0).collect::<Vec<_>>(),
                        w,
                        h,
                        ColorSpace::Luma,
                    ),
                };
                let out = img
                    .resize(ResizeDimensions::Exact(23, h), method)
                    .unwrap()
                    .flatten_to_u8()
                    .remove(0);
                for (i, &v) in out.iter().enumerate() {
                    let want = if (i / 23) % 2 == 0 { 0 } else { 255 };
                    assert_eq!(v, want, "{method:?} depth {depth} sample {i}");
                }
            }
        }
    }

    #[test]
    fn simd_and_portable_dot_products_agree() {
        let samples: Vec<i16> = (0..200).map(|i| ((i * 7919) % 8192) as i16).collect();
        let weights: Vec<i16> = (0..96)
            .map(|i| ((i * 104_729) % 4001) as i16 - 2000)
            .collect();
        for len in [8, 16, 24, 96] {
            for start in [0, 3, 50] {
                let s = &samples[start..start + len];
                let w = &weights[..len];
                assert_eq!(
                    dot_i16(s, w),
                    dot_i16_portable(s, w),
                    "len {len} start {start}"
                );
            }
        }
        for len in [0, 1, 7, 8, 9, 31, 64, 67] {
            let r0 = &samples[..len];
            let r1 = &samples[100..100 + len];
            let mut a = vec![5_i32; len];
            let mut b = a.clone();
            accumulate_rows_i16(&mut a, r0, r1, -1234, 31000);
            accumulate_rows_i16_portable(&mut b, r0, r1, -1234, 31000);
            assert_eq!(a, b, "len {len}");
        }
    }

    #[test]
    fn u8_fixed_point_follows_f32() {
        // the u8 engine against the same image resampled in f32
        let (w, h) = (97, 61);
        let px: Vec<u8> = (0..w * h * 3).map(|i| ((i * 7919) % 251) as u8).collect();
        for method in METHODS {
            for linear in [false, true] {
                for (nw, nh) in [(31, 17), (200, 150), (97, 20), (13, 61)] {
                    let mut a = Image::from_u8(&px, w, h, ColorSpace::RGB);
                    let floats: Vec<f32> = px.iter().map(|&v| f32::from(v) / 255.0).collect();
                    let mut b = Image::from_f32(&floats, w, h, ColorSpace::RGB);
                    if linear {
                        a.metadata_mut().set_color_trc(ColorCharacteristics::Linear);
                        b.metadata_mut().set_color_trc(ColorCharacteristics::Linear);
                    }
                    Resize::new(ResizeDimensions::Exact(nw, nh), method)
                        .execute(&mut a)
                        .unwrap();
                    Resize::new(ResizeDimensions::Exact(nw, nh), method)
                        .execute(&mut b)
                        .unwrap();
                    let a = a.flatten_to_u8().remove(0);
                    let b = b.flatten_to_u8().remove(0);
                    let worst = a.iter().zip(&b).map(|(x, y)| x.abs_diff(*y)).max().unwrap();
                    assert!(
                        worst <= 1,
                        "{method:?} linear={linear} {nw}x{nh}: off by {worst}"
                    );
                }
            }
        }
    }
}
