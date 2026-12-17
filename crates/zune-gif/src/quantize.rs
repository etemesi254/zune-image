/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Palettes for the encoder: exact ones for images with few colors, and a
//! quantizer for the rest.
//!
//! The quantizer builds a histogram with 5 bits per channel, keeping the mean
//! color of each bin, splits it with median cut into boxes of least squared
//! error, then refines the box colors with a few rounds of k-means. Pixels are
//! mapped to the nearest palette color through a cache with 6 bits per
//! channel.

use alloc::vec;
use alloc::vec::Vec;

use crate::constants::GOLDEN_RATIO_HASH;

/// log2 of the number of slots in [`ColorMap`]
const MAP_BITS: u32 = 10;
/// Number of slots in [`ColorMap`], well above the 256 colors it holds
const MAP_SLOTS: usize = 1 << MAP_BITS;

/// An exact map from opaque colors (packed `0xFFBBGGRR`, never 0) to palette
/// indices, holding at most `limit` colors
pub(crate) struct ColorMap {
    keys: Vec<u32>,
    values: Vec<u8>,
    colors: Vec<u32>,
    limit: usize,
}

impl ColorMap {
    pub(crate) fn new(limit: usize) -> ColorMap {
        debug_assert!(limit <= 256);
        ColorMap {
            keys: vec![0; MAP_SLOTS],
            values: vec![0; MAP_SLOTS],
            colors: Vec::with_capacity(limit),
            limit,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.keys.fill(0);
        self.colors.clear();
    }

    #[inline(always)]
    fn slot(color: u32) -> usize {
        (color.wrapping_mul(GOLDEN_RATIO_HASH) >> (32 - MAP_BITS)) as usize
    }

    /// Add a color; false if it is new and the map is already full
    #[inline]
    pub(crate) fn insert(&mut self, color: u32) -> bool {
        let mut slot = Self::slot(color);
        loop {
            let key = self.keys[slot];
            if key == color {
                return true;
            }
            if key == 0 {
                if self.colors.len() == self.limit {
                    return false;
                }
                self.keys[slot] = color;
                self.values[slot] = self.colors.len() as u8;
                self.colors.push(color);
                return true;
            }
            slot = (slot + 1) & (MAP_SLOTS - 1);
        }
    }

    /// The index of a color that was inserted
    #[inline]
    pub(crate) fn get(&self, color: u32) -> u8 {
        let mut slot = Self::slot(color);
        loop {
            let key = self.keys[slot];
            if key == color {
                return self.values[slot];
            }
            debug_assert!(key != 0, "color not in the map");
            if key == 0 {
                return 0;
            }
            slot = (slot + 1) & (MAP_SLOTS - 1);
        }
    }

    /// Whether no color was inserted
    pub(crate) fn is_empty(&self) -> bool {
        self.colors.is_empty()
    }

    /// The colors as RGB, in index order
    pub(crate) fn palette(&self) -> Vec<[u8; 3]> {
        self.colors.iter().map(|&c| unpack(c)).collect()
    }
}

#[inline(always)]
pub(crate) fn unpack(color: u32) -> [u8; 3] {
    [color as u8, (color >> 8) as u8, (color >> 16) as u8]
}

/// A histogram bin: mean color and weight
#[derive(Copy, Clone)]
struct Bin {
    color: [f32; 3],
    weight: f32,
}

/// Builds palettes for images with too many colors, and maps colors to them
pub(crate) struct Quantizer {
    counts: Vec<u32>,
    sums: Vec<[u64; 3]>,
    touched: Vec<u16>,
    /// Nearest palette index for each 6 bit per channel color, `u16::MAX` if
    /// not computed yet
    cache: Vec<u16>,
}

impl Quantizer {
    pub(crate) fn new() -> Quantizer {
        Quantizer {
            counts: vec![0; 1 << 15],
            sums: vec![[0; 3]; 1 << 15],
            touched: Vec::new(),
            cache: vec![u16::MAX; 1 << 18],
        }
    }

    /// Add an opaque color to the histogram
    #[inline(always)]
    pub(crate) fn add(&mut self, rgb: [u8; 3]) {
        let bin = (usize::from(rgb[0] >> 3) << 10)
            | (usize::from(rgb[1] >> 3) << 5)
            | usize::from(rgb[2] >> 3);
        if self.counts[bin] == 0 {
            self.touched.push(bin as u16);
        }
        self.counts[bin] += 1;
        let sum = &mut self.sums[bin];
        sum[0] += u64::from(rgb[0]);
        sum[1] += u64::from(rgb[1]);
        sum[2] += u64::from(rgb[2]);
    }

    /// Build a palette of at most `max_colors` colors from the colors added
    /// since the last call, refined with `iterations` rounds of k-means, and
    /// reset the histogram. Also resets the nearest color cache.
    pub(crate) fn build(&mut self, max_colors: usize, iterations: usize) -> Vec<[u8; 3]> {
        let mut bins: Vec<Bin> = self
            .touched
            .iter()
            .map(|&b| {
                let b = usize::from(b);
                let n = self.counts[b] as f64;
                let s = self.sums[b];
                Bin {
                    color: [
                        (s[0] as f64 / n) as f32,
                        (s[1] as f64 / n) as f32,
                        (s[2] as f64 / n) as f32,
                    ],
                    weight: n as f32,
                }
            })
            .collect();
        for &b in &self.touched {
            self.counts[usize::from(b)] = 0;
            self.sums[usize::from(b)] = [0; 3];
        }
        self.touched.clear();
        self.cache.fill(u16::MAX);

        if bins.is_empty() {
            return vec![[0, 0, 0]];
        }
        // deterministic order whatever the pixel order was
        bins.sort_unstable_by(|a, b| {
            a.color
                .partial_cmp(&b.color)
                .unwrap_or(core::cmp::Ordering::Equal)
        });

        let mut palette = median_cut(&mut bins, max_colors);
        for _ in 0..iterations {
            if !kmeans_step(&bins, &mut palette) {
                break;
            }
        }
        let mut out: Vec<[u8; 3]> = palette
            .iter()
            .map(|c| [round(c[0]), round(c[1]), round(c[2])])
            .collect();
        out.dedup();
        out
    }

    /// The index of the palette color nearest to `rgb`, cached per 6 bit
    /// color. The palette must be the one the cache was reset for.
    #[inline]
    pub(crate) fn nearest(&mut self, palette: &[[u8; 3]], rgb: [u8; 3]) -> u8 {
        let key = (usize::from(rgb[0] >> 2) << 12)
            | (usize::from(rgb[1] >> 2) << 6)
            | usize::from(rgb[2] >> 2);
        let cached = self.cache[key];
        if cached != u16::MAX {
            return cached as u8;
        }
        let index = nearest(palette, rgb);
        self.cache[key] = u16::from(index);
        index
    }
}

fn round(v: f32) -> u8 {
    (v + 0.5).clamp(0.0, 255.0) as u8
}

/// The index of the palette color nearest to `rgb`, uncached
pub(crate) fn nearest(palette: &[[u8; 3]], rgb: [u8; 3]) -> u8 {
    let mut best = 0;
    let mut best_dist = u32::MAX;
    for (i, c) in palette.iter().enumerate() {
        let dr = i32::from(c[0]) - i32::from(rgb[0]);
        let dg = i32::from(c[1]) - i32::from(rgb[1]);
        let db = i32::from(c[2]) - i32::from(rgb[2]);
        let dist = (dr * dr + dg * dg + db * db) as u32;
        if dist < best_dist {
            best_dist = dist;
            best = i;
            if dist == 0 {
                break;
            }
        }
    }
    best as u8
}

/// Weight, weighted sums and weighted sums of squares of some bins
struct Stats {
    weight: f64,
    sum: [f64; 3],
    sum_sq: [f64; 3],
}

impl Stats {
    fn of(bins: &[Bin]) -> Stats {
        let mut s = Stats {
            weight: 0.0,
            sum: [0.0; 3],
            sum_sq: [0.0; 3],
        };
        for b in bins {
            let w = f64::from(b.weight);
            s.weight += w;
            for c in 0..3 {
                let v = f64::from(b.color[c]);
                s.sum[c] += w * v;
                s.sum_sq[c] += w * v * v;
            }
        }
        s
    }
    /// Weighted variance times weight of one channel
    fn error(&self, channel: usize) -> f64 {
        self.sum_sq[channel] - self.sum[channel] * self.sum[channel] / self.weight
    }
    fn total_error(&self) -> f64 {
        self.error(0) + self.error(1) + self.error(2)
    }
    fn mean(&self) -> [f32; 3] {
        [
            (self.sum[0] / self.weight) as f32,
            (self.sum[1] / self.weight) as f32,
            (self.sum[2] / self.weight) as f32,
        ]
    }
}

/// Split the bins into at most `max_colors` boxes, always splitting the box
/// with the largest squared error at the weighted median of its widest
/// channel. Returns the mean color of each box.
fn median_cut(bins: &mut [Bin], max_colors: usize) -> Vec<[f32; 3]> {
    // (start, end, error) of each box over `bins`
    let mut boxes: Vec<(usize, usize, f64)> = vec![(0, bins.len(), Stats::of(bins).total_error())];
    while boxes.len() < max_colors {
        let Some((pick, _)) = boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| b.1 - b.0 > 1 && b.2 > 0.0)
            .max_by(|a, b| {
                a.1 .2
                    .partial_cmp(&b.1 .2)
                    .unwrap_or(core::cmp::Ordering::Equal)
            })
        else {
            break;
        };
        let (start, end, _) = boxes[pick];
        let slice = &mut bins[start..end];
        let stats = Stats::of(slice);
        let channel = (0..3)
            .max_by(|&a, &b| {
                stats
                    .error(a)
                    .partial_cmp(&stats.error(b))
                    .unwrap_or(core::cmp::Ordering::Equal)
            })
            .unwrap();
        slice.sort_unstable_by(|a, b| {
            a.color[channel]
                .partial_cmp(&b.color[channel])
                .unwrap_or(core::cmp::Ordering::Equal)
        });
        // first position where the weight before it reaches half
        let half = stats.weight / 2.0;
        let mut acc = 0.0;
        let mut split = 1;
        for (i, b) in slice.iter().enumerate() {
            acc += f64::from(b.weight);
            if acc >= half {
                split = i + 1;
                break;
            }
        }
        let split = split.clamp(1, slice.len() - 1);
        let left = Stats::of(&slice[..split]).total_error();
        let right = Stats::of(&slice[split..]).total_error();
        boxes[pick] = (start, start + split, left);
        boxes.push((start + split, end, right));
    }
    boxes
        .iter()
        .map(|&(start, end, _)| Stats::of(&bins[start..end]).mean())
        .collect()
}

/// One round of k-means over the bins; returns whether any color moved
fn kmeans_step(bins: &[Bin], palette: &mut [[f32; 3]]) -> bool {
    let mut sums = vec![[0.0_f64; 4]; palette.len()];
    for b in bins {
        let mut best = 0;
        let mut best_dist = f32::MAX;
        for (i, c) in palette.iter().enumerate() {
            let dr = c[0] - b.color[0];
            let dg = c[1] - b.color[1];
            let db = c[2] - b.color[2];
            let dist = dr * dr + dg * dg + db * db;
            if dist < best_dist {
                best_dist = dist;
                best = i;
            }
        }
        let w = f64::from(b.weight);
        let s = &mut sums[best];
        s[0] += w * f64::from(b.color[0]);
        s[1] += w * f64::from(b.color[1]);
        s[2] += w * f64::from(b.color[2]);
        s[3] += w;
    }
    let mut moved = false;
    for (c, s) in palette.iter_mut().zip(&sums) {
        if s[3] > 0.0 {
            let new = [
                (s[0] / s[3]) as f32,
                (s[1] / s[3]) as f32,
                (s[2] / s[3]) as f32,
            ];
            if (new[0] - c[0]).abs() + (new[1] - c[1]).abs() + (new[2] - c[2]).abs() > 0.05 {
                moved = true;
            }
            *c = new;
        }
    }
    moved
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_map_is_exact_and_limited() {
        let mut map = ColorMap::new(3);
        assert!(map.insert(0xFF00_0001));
        assert!(map.insert(0xFF00_0002));
        assert!(map.insert(0xFF00_0001));
        assert!(map.insert(0xFF00_0003));
        assert!(!map.insert(0xFF00_0004));
        assert_eq!(map.get(0xFF00_0002), 1);
        assert_eq!(map.palette(), [[1, 0, 0], [2, 0, 0], [3, 0, 0]]);
    }

    #[test]
    fn quantizer_keeps_few_distinct_colors() {
        let mut q = Quantizer::new();
        let colors = [[10, 20, 30], [200, 100, 0], [0, 255, 0]];
        for i in 0..3000 {
            q.add(colors[i % 3]);
        }
        let palette = q.build(255, 3);
        assert_eq!(palette.len(), 3);
        for c in colors {
            let i = q.nearest(&palette, c);
            assert_eq!(palette[usize::from(i)], c);
        }
    }

    #[test]
    fn quantizer_limits_colors_with_small_error() {
        let mut q = Quantizer::new();
        let mut pixels = Vec::new();
        for r in (0..=255).step_by(5) {
            for g in (0..=255).step_by(7) {
                for b in (0..=255).step_by(31) {
                    pixels.push([r as u8, g as u8, b as u8]);
                }
            }
        }
        for &p in &pixels {
            q.add(p);
        }
        let palette = q.build(255, 4);
        assert!(palette.len() <= 255 && palette.len() > 200);
        let mut err = 0.0;
        for &p in &pixels {
            let c = palette[usize::from(q.nearest(&palette, p))];
            for k in 0..3 {
                err += (f64::from(c[k]) - f64::from(p[k])).powi(2);
            }
        }
        let rmse = (err / (pixels.len() * 3) as f64).sqrt();
        // a uniform cube in 255 cells of about 40 levels a side: 40 / sqrt(12) = 11.6
        assert!(rmse < 13.0, "rmse {rmse}");
    }
}
