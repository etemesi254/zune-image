/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! From stored samples to the pixels of an image: choosing and scaling
//! samples, palettes, YCbCr and L*a*b*

use alloc::vec;
use alloc::vec::Vec;

use zune_core::bit_depth::BitDepth;

use crate::enums::{Photometric, SampleFormat};
use crate::samples::{f16_to_f32, f24_to_f32, max_value};

/// A row of whole pixels, as [`RowReader`](crate::samples::RowReader) leaves
/// them
#[derive(Copy, Clone)]
pub(crate) struct Pixels<'a> {
    pub data: &'a [u8],
    /// Bits of the samples of a pixel
    pub bits: &'a [u8],
    /// Bytes per sample in `data`
    pub storage: usize,
    pub format: SampleFormat,
}

impl<'a> Pixels<'a> {
    fn iter(&self) -> core::slice::ChunksExact<'a, u8> {
        self.data.chunks_exact(self.storage * self.bits.len())
    }
}

/// The conversion a page needs
#[derive(Clone)]
pub(crate) enum Color {
    /// The samples are the colors
    Direct(Direct),
    Palette(Palette),
    YCbCr(YCbCr),
    Lab(Lab),
}

impl Color {
    /// Convert a row of pixels to samples of type `depth`, in native byte
    /// order
    pub fn convert(&self, pixels: Pixels, depth: BitDepth, out: &mut [u8]) {
        match self {
            Color::Direct(direct) => direct.convert(pixels, depth, out),
            Color::Palette(palette) => palette.convert(pixels, out),
            Color::YCbCr(ycbcr) => ycbcr.convert(pixels, out),
            Color::Lab(lab) => lab.convert(pixels, out),
        }
    }
}

#[inline(always)]
fn u16_at(data: &[u8], index: usize) -> u16 {
    u16::from_ne_bytes(data[index * 2..index * 2 + 2].try_into().unwrap())
}

#[inline(always)]
fn u32_at(data: &[u8], index: usize) -> u32 {
    u32::from_ne_bytes(data[index * 4..index * 4 + 4].try_into().unwrap())
}

/// Scale a value of `bits` bits, up to 16, so that the largest becomes `to`.
/// Rounds to the nearest value.
#[inline(always)]
fn scale(value: u32, bits: u8, to: u32) -> u32 {
    let max = max_value(bits) as u32;
    (value * to + max / 2) / max
}

/// Takes samples as they are, scaled to the full range
#[derive(Clone)]
pub(crate) struct Direct {
    /// Which sample becomes each component
    samples: Vec<usize>,
    /// The first sample is 0 for white
    invert: bool,
    /// Results for all values of 8 bit samples and smaller, for each
    /// component. Empty if they don't change
    tables: Vec<[u8; 256]>,
    /// Results for all values of samples of 9 to 15 bits, if all have the same
    /// size
    wide_table: Vec<u16>,
}

impl Direct {
    pub fn new(samples: Vec<usize>, invert: bool, bits: &[u8]) -> Direct {
        let mut tables = Vec::new();
        let small = bits.iter().all(|&b| b <= 8);
        if small && (invert || samples.iter().any(|&s| bits[s] != 8)) {
            tables = samples
                .iter()
                .enumerate()
                .map(|(component, &sample)| {
                    let max = max_value(bits[sample]) as u32;
                    core::array::from_fn(|value| {
                        let scaled = scale((value as u32).min(max), bits[sample], 255) as u8;
                        if invert && component == 0 {
                            255 - scaled
                        } else {
                            scaled
                        }
                    })
                })
                .collect();
        }
        let mut wide_table = Vec::new();
        if matches!(bits[0], 9..=15) && bits.iter().all(|&b| b == bits[0]) {
            wide_table = (0..1 << bits[0])
                .map(|value| scale(value, bits[0], 65535) as u16)
                .collect();
        }
        Direct {
            samples,
            invert,
            tables,
            wide_table,
        }
    }

    pub fn num_components(&self) -> usize {
        self.samples.len()
    }

    /// For each component its sample, and the conversion for an image that has
    /// only this sample
    pub fn components(&self) -> impl Iterator<Item = (usize, Direct)> + '_ {
        self.samples.iter().enumerate().map(|(i, &sample)| {
            let direct = Direct {
                samples: vec![0],
                invert: self.invert && i == 0,
                tables: self.tables.get(i).copied().into_iter().collect(),
                wide_table: self.wide_table.clone(),
            };
            (sample, direct)
        })
    }

    /// Whether the samples don't change at all, if they already have the size
    /// of the result
    pub fn is_identity(&self, stored: usize) -> bool {
        !self.invert && self.samples.len() == stored
    }

    fn convert(&self, pixels: Pixels, depth: BitDepth, out: &mut [u8]) {
        let bits = pixels.bits;
        let components = self.samples.len();
        match depth {
            BitDepth::Eight if components == 1 && bits.len() == 1 && !self.tables.is_empty() => {
                let table = &self.tables[0];
                for (o, &p) in out.iter_mut().zip(pixels.data) {
                    *o = table[usize::from(p)];
                }
            }
            BitDepth::Eight if !self.tables.is_empty() => {
                for (o, p) in out.chunks_exact_mut(components).zip(pixels.iter()) {
                    for ((o, &s), table) in o.iter_mut().zip(&self.samples).zip(&self.tables) {
                        *o = table[usize::from(p[s])];
                    }
                }
            }
            BitDepth::Eight if self.is_identity(bits.len()) => {
                out.copy_from_slice(&pixels.data[..out.len()]);
            }
            BitDepth::Eight => {
                for (o, p) in out.chunks_exact_mut(components).zip(pixels.iter()) {
                    for (o, &s) in o.iter_mut().zip(&self.samples) {
                        *o = p[s];
                    }
                }
            }
            BitDepth::Sixteen => {
                for (o, p) in out.chunks_exact_mut(components * 2).zip(pixels.iter()) {
                    for (c, (o, &s)) in o.chunks_exact_mut(2).zip(&self.samples).enumerate() {
                        let mut v = u16_at(p, s);
                        if let Some(&scaled) = self.wide_table.get(usize::from(v)) {
                            v = scaled;
                        } else if bits[s] != 16 {
                            v = scale(u32::from(v), bits[s], 65535) as u16;
                        }
                        if self.invert && c == 0 {
                            v = 65535 - v;
                        }
                        o.copy_from_slice(&v.to_ne_bytes());
                    }
                }
            }
            _ => match (pixels.format, bits[0]) {
                (SampleFormat::Float, 16) => {
                    self.floats(pixels, out, |p, s| f16_to_f32(u16_at(p, s)));
                }
                (SampleFormat::Float, 24) => {
                    self.floats(pixels, out, |p, s| f24_to_f32(u32_at(p, s)));
                }
                (SampleFormat::Float, 32) => {
                    self.floats(pixels, out, |p, s| f32::from_bits(u32_at(p, s)));
                }
                (SampleFormat::Float, _) => self.floats(pixels, out, |p, s| {
                    f64::from_ne_bytes(p[s * 8..s * 8 + 8].try_into().unwrap()) as f32
                }),
                _ => self.floats(pixels, out, |p, s| {
                    (f64::from(u32_at(p, s)) / max_value(bits[s]) as f64) as f32
                }),
            },
        }
    }

    #[inline(always)]
    fn floats(&self, pixels: Pixels, out: &mut [u8], read: impl Fn(&[u8], usize) -> f32) {
        let components = self.samples.len();
        for (o, p) in out.chunks_exact_mut(components * 4).zip(pixels.iter()) {
            for (c, (o, &s)) in o.chunks_exact_mut(4).zip(&self.samples).enumerate() {
                let mut v = read(p, s);
                if self.invert && c == 0 {
                    v = 1.0 - v;
                }
                o.copy_from_slice(&v.to_ne_bytes());
            }
        }
    }
}

/// A color map
#[derive(Clone)]
pub(crate) struct Palette {
    /// A color for every index, in the range of the depth
    colors: Vec<[u16; 3]>,
    /// The colors have 8 bits
    eight: bool,
    /// Which sample is alpha
    alpha: Option<usize>,
}

impl Palette {
    /// `map` has all reds, then all greens, then all blues, 16 bits each
    pub fn new(map: &[u64], bits: u8, alpha: Option<usize>) -> Palette {
        let entries = 1 << bits;
        let stored = (map.len() / 3).min(entries);
        let all = |test: fn(u64) -> bool| map.iter().all(|&v| test(v));
        // Most maps hold 8 bit colors. They should be repeated in both bytes,
        // but some writers only fill the high or even the low one
        let in_low_byte = all(|v| v < 256);
        let eight = in_low_byte || all(|v| v & 255 == 0) || all(|v| v >> 8 == v & 255);
        let value = |i: usize| {
            let v = map[i] as u16;
            if eight && !in_low_byte {
                v >> 8
            } else {
                v
            }
        };
        let mut colors: Vec<[u16; 3]> = (0..stored)
            .map(|i| {
                [
                    value(i),
                    value(i + map.len() / 3),
                    value(i + map.len() / 3 * 2),
                ]
            })
            .collect();
        colors.resize(entries, [0; 3]);
        Palette {
            colors,
            eight,
            alpha,
        }
    }

    pub fn depth(&self) -> BitDepth {
        if self.eight {
            BitDepth::Eight
        } else {
            BitDepth::Sixteen
        }
    }

    fn convert(&self, pixels: Pixels, out: &mut [u8]) {
        let read = |p: &[u8], s: usize| match pixels.storage {
            1 => u16::from(p[s]),
            _ => u16_at(p, s),
        };
        if self.eight && pixels.storage == 1 && self.alpha.is_none() {
            // by far the most common
            let colors: [[u8; 3]; 256] = core::array::from_fn(|i| {
                self.colors
                    .get(i)
                    .map_or([0; 3], |color| color.map(|v| v as u8))
            });
            for (o, p) in out.chunks_exact_mut(3).zip(pixels.iter()) {
                o.copy_from_slice(&colors[usize::from(p[0])]);
            }
            return;
        }
        let components = 3 + usize::from(self.alpha.is_some());
        let size = if self.eight { 1 } else { 2 };
        let max = if self.eight { 255 } else { 65535 };
        for (o, p) in out.chunks_exact_mut(components * size).zip(pixels.iter()) {
            let color = self.colors.get(usize::from(read(p, 0))).unwrap_or(&[0; 3]);
            let alpha = self
                .alpha
                .map(|s| scale(u32::from(read(p, s)), pixels.bits[s], max) as u16);
            for (o, v) in o
                .chunks_exact_mut(size)
                .zip(color.iter().copied().chain(alpha))
            {
                if self.eight {
                    o[0] = v as u8;
                } else {
                    o.copy_from_slice(&v.to_ne_bytes());
                }
            }
        }
    }
}

/// YCbCr that is not in a JPEG
#[derive(Clone)]
pub(crate) struct YCbCr {
    /// What Y, Cr for red, Cb for green, Cr for green and Cb for blue add
    factors: [f32; 5],
    /// The values that stand for black and white, or no color and the most of
    /// it, for Y, Cb and Cr. `None` for the full range
    reference: Option<[f32; 6]>,
    alpha: Option<usize>,
}

/// How much red, green and blue add to Y, from ITU-R BT.601
const DEFAULT_LUMA: [f32; 3] = [0.299, 0.587, 0.114];

impl YCbCr {
    pub fn new(luma: Option<[f32; 3]>, reference: Option<[f32; 6]>, alpha: Option<usize>) -> YCbCr {
        let [r, g, b] = luma.filter(|l| l[1] != 0.0).unwrap_or(DEFAULT_LUMA);
        let (from_cr, from_cb) = (2.0 - 2.0 * r, 2.0 - 2.0 * b);
        YCbCr {
            factors: [1.0, from_cr, -b * from_cb / g, -r * from_cr / g, from_cb],
            reference: reference.filter(|v| v[0] != v[1] && v[2] != v[3] && v[4] != v[5]),
            alpha,
        }
    }

    /// Whether this is the YCbCr of ordinary JPEG files
    pub fn is_usual(&self) -> bool {
        let usual = YCbCr::new(None, None, None);
        let close = |a: &[f32], b: &[f32], by| a.iter().zip(b).all(|(a, b)| (a - b).abs() < by);
        close(&self.factors, &usual.factors, 0.01)
            && self
                .reference
                .is_none_or(|r| close(&r, &[0.0, 255.0, 128.0, 255.0, 128.0, 255.0], 1.5))
    }

    fn convert(&self, pixels: Pixels, out: &mut [u8]) {
        let eight = pixels.storage == 1;
        let (max, size) = if eight { (255.0_f32, 1) } else { (65535.0, 2) };
        let half = if eight { 128.0 } else { 32768.0 };
        let reference = self.reference.unwrap_or([0.0, max, half, max, half, max]);
        let read = |p: &[u8], s: usize| {
            if eight {
                f32::from(p[s])
            } else {
                f32::from(u16_at(p, s))
            }
        };
        let chroma_range = max - half;
        let ranges = [max, chroma_range, chroma_range];
        // subtract the first, multiply by the second
        let levels: [(f32, f32); 3] = core::array::from_fn(|i| {
            let (low, high) = (reference[i * 2], reference[i * 2 + 1]);
            (low, ranges[i] / (high - low))
        });
        let [y_factor, red_cr, green_cb, green_cr, blue_cb] = self.factors;
        let components = 3 + usize::from(self.alpha.is_some());
        for (o, p) in out.chunks_exact_mut(components * size).zip(pixels.iter()) {
            let [y, cb, cr] = core::array::from_fn(|i| (read(p, i) - levels[i].0) * levels[i].1);
            let y = y * y_factor;
            let colors = [
                y + red_cr * cr,
                y + green_cb * cb + green_cr * cr,
                y + blue_cb * cb,
            ];
            for (o, v) in o.chunks_exact_mut(size).zip(colors) {
                write_rounded(o, v, max);
            }
            if let Some(s) = self.alpha {
                write_rounded(&mut o[3 * size..], read(p, s), max);
            }
        }
    }
}

/// Write `value`, limited to 0 to `max`, as an integer of the size of `out`
#[inline(always)]
fn write_rounded(out: &mut [u8], value: f32, max: f32) {
    let value = (value + 0.5).clamp(0.0, max) as u16;
    match out {
        [o] => *o = value as u8,
        _ => out.copy_from_slice(&value.to_ne_bytes()),
    }
}

/// CIE L*a*b*, converted to sRGB
#[derive(Clone)]
pub(crate) struct Lab {
    photometric: Photometric,
    alpha: Option<usize>,
}

/// The white point of L*a*b* values in TIFF, D50
const WHITE: [f32; 3] = [0.964_22, 1.0, 0.825_21];
/// XYZ relative to D50 to linear sRGB
const XYZ_TO_RGB: [[f32; 3]; 3] = [
    [3.133_856, -1.616_866_7, -0.490_614_6],
    [-0.978_768_4, 1.916_141_5, 0.033_454],
    [0.071_945_3, -0.228_991_4, 1.405_242_7],
];

impl Lab {
    pub fn new(photometric: Photometric, alpha: Option<usize>) -> Lab {
        Lab { photometric, alpha }
    }

    /// L*, a* and b* from samples of `bytes` bytes
    fn values(&self, samples: [u16; 3], bytes: usize) -> [f32; 3] {
        let [l, a, b] = samples;
        let max = if bytes == 1 { 255.0 } else { 65535.0 };
        let [lf, af, bf] = samples.map(f32::from);
        match (self.photometric, bytes) {
            // a and b are signed
            (Photometric::CieLab, 1) => [
                lf * 100.0 / max,
                f32::from(a as u8 as i8),
                f32::from(b as u8 as i8),
            ],
            (Photometric::CieLab, _) => [
                f32::from(l) * 100.0 / max,
                f32::from(a as i16) / 256.0,
                f32::from(b as i16) / 256.0,
            ],
            (Photometric::ItuLab, _) => [
                lf * 100.0 / max,
                af * 170.0 / max - 85.0,
                bf * 200.0 / max - 75.0,
            ],
            (_, 1) => [lf * 100.0 / max, af - 128.0, bf - 128.0],
            // 100 is 0xFF00 in ICC profiles with 16 bits
            _ => [lf * 100.0 / 65280.0, af / 256.0 - 128.0, bf / 256.0 - 128.0],
        }
    }

    fn convert(&self, pixels: Pixels, out: &mut [u8]) {
        let size = pixels.storage;
        let max = if size == 1 { 255.0 } else { 65535.0 };
        let read = |p: &[u8], s: usize| {
            if size == 1 {
                u16::from(p[s])
            } else {
                u16_at(p, s)
            }
        };
        let components = 3 + usize::from(self.alpha.is_some());
        for (o, p) in out.chunks_exact_mut(components * size).zip(pixels.iter()) {
            let lab = self.values([read(p, 0), read(p, 1), read(p, 2)], size);
            for (o, v) in o.chunks_exact_mut(size).zip(lab_to_srgb(lab)) {
                write_rounded(o, v * max, max);
            }
            if let Some(s) = self.alpha {
                write_rounded(&mut o[3 * size..], f32::from(read(p, s)), max);
            }
        }
    }
}

fn lab_to_srgb([l, a, b]: [f32; 3]) -> [f32; 3] {
    let y = (l + 16.0) / 116.0;
    let f = [y + a / 500.0, y, y - b / 200.0];
    let xyz: [f32; 3] = core::array::from_fn(|i| {
        let t = f[i];
        // a straight line close to black
        let v = if t > 6.0 / 29.0 { t * t * t } else { (t - 4.0 / 29.0) * (108.0 / 841.0) };
        v * WHITE[i]
    });
    XYZ_TO_RGB.map(|row| {
        let linear = row[0] * xyz[0] + row[1] * xyz[1] + row[2] * xyz[2];
        srgb_encode(linear.clamp(0.0, 1.0))
    })
}

/// The sRGB transfer function for 0 to 1
fn srgb_encode(linear: f32) -> f32 {
    if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * power_5_12(linear) - 0.055
    }
}

/// `x` to the power of 1 / 2.4, for `x` from 0.003 to 1. Without the standard
/// library there is no `powf`.
fn power_5_12(x: f32) -> f32 {
    // Newton's method for the 12th root. Dividing the bits of a float by 12
    // divides its logarithm, which is a good first guess
    const ONE: u32 = 0x3F80_0000;
    let mut root = f32::from_bits(ONE - (ONE - x.to_bits().min(ONE)) / 12);
    for _ in 0..4 {
        let p2 = root * root;
        let p4 = p2 * p2;
        let p11 = p4 * p4 * p2 * root;
        root = (11.0 * root + x / p11) / 12.0;
    }
    let p2 = root * root;
    p2 * p2 * root
}

#[cfg(test)]
mod tests {
    use super::{lab_to_srgb, power_5_12, scale};

    #[test]
    fn scaling_rounds_to_nearest() {
        for bits in 1..=16_u8 {
            let max = (1_u32 << bits) - 1;
            let to = if bits <= 8 { 255 } else { 65535 };
            for v in 0..=max {
                let exact = (f64::from(v) * f64::from(to) / f64::from(max)).round();
                assert_eq!(f64::from(scale(v, bits, to)), exact, "{v} of {bits} bits");
            }
        }
    }

    #[test]
    fn power_is_accurate() {
        for i in 1..=100_000 {
            let x = 0.003 + 0.997 * i as f32 / 100_000.0;
            let exact = f64::from(x).powf(1.0 / 2.4);
            assert!((f64::from(power_5_12(x)) - exact).abs() < 2e-6, "{x}");
        }
    }

    #[test]
    fn known_lab_colors() {
        // sRGB primaries, adapted to D50
        for (lab, rgb) in [
            ([100.0, 0.0, 0.0], [1.0, 1.0, 1.0]),
            ([0.0, 0.0, 0.0], [0.0, 0.0, 0.0]),
            ([54.29, 80.81, 69.89], [1.0, 0.0, 0.0]),
            ([87.82, -79.29, 80.99], [0.0, 1.0, 0.0]),
            ([29.57, 68.30, -112.03], [0.0, 0.0, 1.0]),
        ] {
            for (a, b) in lab_to_srgb(lab).iter().zip(rgb) {
                assert!((a - b).abs() < 0.01, "{lab:?} gives {:?}", lab_to_srgb(lab));
            }
        }
    }
}
