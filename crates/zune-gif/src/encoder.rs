/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use alloc::vec;
use alloc::vec::Vec;

use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::{ZByteWriterTrait, ZWriter};
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;

use crate::constants::{
    APPLICATION_BLOCK_SIZE, APPLICATION_LABEL, BLOCK_TERMINATOR, COLOR_RESOLUTION_8_BITS,
    COLOR_TABLE_FLAG, DISPOSAL_SHIFT, EXTENSION_INTRODUCER, GIF89A_SIGNATURE,
    GRAPHIC_CONTROL_BLOCK_SIZE, GRAPHIC_CONTROL_LABEL, IMAGE_SEPARATOR, LOOP_SUB_BLOCK_ID,
    LOOP_SUB_BLOCK_SIZE, MIN_LZW_CODE_SIZE, NETSCAPE_APPLICATION, TRAILER, TRANSPARENT_COLOR_FLAG,
};
use crate::enums::DisposalMethod;
use crate::errors::GifEncoderErrors;
use crate::lzw::LzwEncoder;
use crate::quantize::{unpack, ColorMap, Quantizer};

/// A GIF encoder, for single images and animations.
///
/// Frames are given whole, the size of the canvas, in Luma, LumaA, RGB or
/// RGBA with 8 bit samples (set in the [`EncoderOptions`]). The encoder works
/// out how to store them:
///
/// - Frames with at most 256 colors (255 when a transparent color is needed)
///   are stored exactly. Otherwise colors are reduced with a palette chosen
///   for the frame (see [`EncoderOptions::set_gif_dither`] for dithering and
///   [`EncoderOptions::set_effort`] for how hard the palette is refined).
/// - One global palette is written when every frame's colors fit in it,
///   otherwise each frame gets its own.
/// - After the first frame, only the rectangle that changed is stored, with
///   the unchanged pixels in it transparent, so the frames decode exactly as
///   given.
/// - Alpha is either fully transparent (below 128) or opaque, as GIF stores it.
///   When pixels turn transparent over the course of the animation, every
///   frame is stored whole and cleared after it is shown, which keeps the
///   output exact.
///
/// # Example
/// ```
/// use zune_core::bit_depth::BitDepth;
/// use zune_core::colorspace::ColorSpace;
/// use zune_core::options::EncoderOptions;
/// use zune_gif::GifEncoder;
///
/// let (width, height) = (32, 16);
/// let frames: Vec<Vec<u8>> = (0..4_u8).map(|i| vec![i * 60; width * height * 3]).collect();
/// let options = EncoderOptions::new(width, height, ColorSpace::RGB, BitDepth::Eight);
///
/// let mut encoder = GifEncoder::new(&frames[0], options);
/// // loop forever, 100 ms per frame
/// encoder.set_animation(0, 10);
/// for frame in &frames[1..] {
///     encoder.add_frame(frame, 10);
/// }
/// let mut gif = Vec::new();
/// encoder.encode(&mut gif).unwrap();
/// assert_eq!(&gif[..6], b"GIF89a");
/// ```
pub struct GifEncoder<'a> {
    options: EncoderOptions,
    first: &'a [u8],
    first_delay: u16,
    frames: Vec<(&'a [u8], u16)>,
    num_plays: u32,
}

/// How the frames after the first are stored
#[derive(Copy, Clone, Eq, PartialEq)]
enum Mode {
    /// Only what changed, drawn over the previous frame, which is kept
    Delta,
    /// The whole frame, with the canvas cleared after each frame. Used when
    /// pixels turn transparent, which drawing over cannot do.
    Whole,
}

impl<'a> GifEncoder<'a> {
    /// An encoder for one image, or the first frame of an animation, with the
    /// width, height and colorspace in `options`
    pub fn new(data: &'a [u8], options: EncoderOptions) -> GifEncoder<'a> {
        GifEncoder {
            options,
            first: data,
            first_delay: 0,
            frames: Vec::new(),
            num_plays: 0,
        }
    }

    /// Make the image an animation that plays `num_plays` times (0 for
    /// forever, the default), showing the first frame for `first_frame_delay`
    /// hundredths of a second
    pub fn set_animation(&mut self, num_plays: u32, first_frame_delay: u16) {
        self.num_plays = num_plays;
        self.first_delay = first_frame_delay;
    }

    /// Add a frame after the ones already added, shown for `delay` hundredths
    /// of a second. It has the same size and colorspace as the first.
    pub fn add_frame(&mut self, data: &'a [u8], delay: u16) {
        self.frames.push((data, delay));
    }

    /// Encode the image, returning the number of bytes written
    pub fn encode<T: ZByteWriterTrait>(&mut self, sink: T) -> Result<usize, GifEncoderErrors> {
        let out = self.encode_to_vec()?;
        let mut writer = ZWriter::new(sink);
        writer.write_all(&out)?;
        Ok(out.len())
    }

    fn encode_to_vec(&self) -> Result<Vec<u8>, GifEncoderErrors> {
        let width = self.options.width();
        let height = self.options.height();
        let colorspace = self.options.colorspace();
        if !(1..=65535).contains(&width) || !(1..=65535).contains(&height) {
            return Err(GifEncoderErrors::InvalidDimensions(width, height));
        }
        if self.options.depth() != BitDepth::Eight {
            return Err(GifEncoderErrors::UnsupportedDepth);
        }
        let components = match colorspace {
            ColorSpace::Luma => 1,
            ColorSpace::LumaA => 2,
            ColorSpace::RGB => 3,
            ColorSpace::RGBA => 4,
            c => return Err(GifEncoderErrors::UnsupportedColorspace(c)),
        };
        let num_pixels = width * height;
        let expected = num_pixels * components;
        let frames: Vec<(&[u8], u16)> = core::iter::once((self.first, self.first_delay))
            .chain(self.frames.iter().copied())
            .collect();
        for (data, _) in &frames {
            if data.len() != expected {
                return Err(GifEncoderErrors::WrongBufferSize(expected, data.len()));
            }
        }
        let animated = frames.len() > 1;

        // First pass: which colors are drawn, and whether pixels ever turn
        // transparent, which decides how frames are stored
        let mut previous = vec![0_u32; num_pixels];
        let mut current = vec![0_u32; num_pixels];
        let mut delta_colors = ColorMap::new(256);
        let mut whole_colors = ColorMap::new(256);
        let (mut delta_fits, mut whole_fits) = (true, true);
        let mut any_transparent = false;
        let mut turns_transparent = false;
        for (k, (data, _)) in frames.iter().enumerate() {
            to_packed(data, components, &mut current);
            for (&c, &p) in current.iter().zip(&previous) {
                if c == 0 {
                    any_transparent = true;
                    turns_transparent |= p != 0;
                    continue;
                }
                if whole_fits && !whole_colors.insert(c) {
                    whole_fits = false;
                }
                if (k == 0 || c != p) && delta_fits && !delta_colors.insert(c) {
                    delta_fits = false;
                }
            }
            core::mem::swap(&mut previous, &mut current);
        }
        let mode = if turns_transparent { Mode::Whole } else { Mode::Delta };
        // animations always keep a transparent index, for unchanged pixels
        let use_transparency = animated || any_transparent;
        let max_colors = if use_transparency { 255 } else { 256 };
        let (colors, fits) = match mode {
            Mode::Delta => (&delta_colors, delta_fits),
            Mode::Whole => (&whole_colors, whole_fits),
        };
        let fits = fits && colors.palette().len() <= max_colors;

        let effort = usize::from(self.options.effort());
        let iterations = if animated { effort.min(8) / 2 } else { effort.min(10) };
        let dither = self.options.gif_dither();
        let mut quantizer = None;

        // the global palette: exact if every frame fits, quantized for a
        // single image with more colors, otherwise each frame gets its own
        let global: Option<Vec<[u8; 3]>> = if fits {
            Some(colors.palette())
        } else if !animated {
            let q = quantizer.get_or_insert_with(Quantizer::new);
            for chunk in frames[0].0.chunks_exact(components) {
                let c = pack(chunk, components);
                if c != 0 {
                    q.add(unpack(c));
                }
            }
            Some(q.build(max_colors, iterations))
        } else {
            None
        };

        let mut out = Vec::with_capacity(expected / 4 + 1024);
        out.extend_from_slice(GIF89A_SIGNATURE);
        out.extend_from_slice(&(width as u16).to_le_bytes());
        out.extend_from_slice(&(height as u16).to_le_bytes());
        match &global {
            Some(palette) => {
                let bits = palette_bits(palette.len() + usize::from(use_transparency));
                // the table's size field holds log2(entries) - 1
                out.push(COLOR_TABLE_FLAG | COLOR_RESOLUTION_8_BITS | (bits - 1));
                out.push(0); // background color index
                out.push(0); // pixel aspect ratio, not given
                write_palette(&mut out, palette, bits);
            }
            None => {
                out.push(COLOR_RESOLUTION_8_BITS);
                out.push(0); // background color index
                out.push(0); // pixel aspect ratio, not given
            }
        }
        if animated && self.num_plays != 1 {
            // NETSCAPE2.0 counts repeats after the first play, 0 for forever
            let repeats = if self.num_plays == 0 {
                0
            } else {
                (self.num_plays - 1).min(u32::from(u16::MAX)) as u16
            };
            out.extend_from_slice(&[
                EXTENSION_INTRODUCER,
                APPLICATION_LABEL,
                APPLICATION_BLOCK_SIZE,
            ]);
            out.extend_from_slice(NETSCAPE_APPLICATION);
            out.extend_from_slice(&[LOOP_SUB_BLOCK_SIZE, LOOP_SUB_BLOCK_ID]);
            out.extend_from_slice(&repeats.to_le_bytes());
            out.push(BLOCK_TERMINATOR);
        }

        // Second pass: write the frames
        let disposal = match (animated, mode) {
            (false, _) => DisposalMethod::Unspecified,
            (true, Mode::Delta) => DisposalMethod::Keep,
            (true, Mode::Whole) => DisposalMethod::Background,
        };
        let global_map = match (&global, fits) {
            (Some(_), true) => Some(colors),
            _ => None,
        };
        let mut local_map = ColorMap::new(255);
        let mut lzw = LzwEncoder::new();
        let mut indices = Vec::new();
        previous.fill(0);
        for (k, (data, delay)) in frames.iter().enumerate() {
            to_packed(data, components, &mut current);
            let drawn = |i: usize, current: &[u32], previous: &[u32]| match mode {
                Mode::Delta => current[i] != 0 && (k == 0 || current[i] != previous[i]),
                Mode::Whole => current[i] != 0,
            };
            // the rectangle to store: the whole canvas for a delta first frame
            // (it starts the animation), otherwise the drawn pixels' bounds
            let rect = if k == 0 && mode == Mode::Delta {
                Some((0, 0, width, height))
            } else {
                bounds(width, height, |i| drawn(i, &current, &previous))
            };
            let (x, y, w, h) = rect.unwrap_or((0, 0, 1, 1));

            // the palette for this frame
            let local_palette;
            let palette: &[[u8; 3]] = if let Some(palette) = &global {
                palette
            } else {
                local_map.clear();
                let mut exact = true;
                for row in y..y + h {
                    for i in row * width + x..row * width + x + w {
                        if drawn(i, &current, &previous) && !local_map.insert(current[i]) {
                            exact = false;
                            break;
                        }
                    }
                    if !exact {
                        break;
                    }
                }
                local_palette = if exact {
                    local_map.palette()
                } else {
                    let q = quantizer.get_or_insert_with(Quantizer::new);
                    for row in y..y + h {
                        for i in row * width + x..row * width + x + w {
                            if drawn(i, &current, &previous) {
                                q.add(unpack(current[i]));
                            }
                        }
                    }
                    q.build(255, iterations)
                };
                if !exact {
                    local_map.clear();
                }
                &local_palette
            };
            let exact_map: Option<&ColorMap> = match &global {
                Some(_) => global_map,
                None if !local_map.is_empty() => Some(&local_map),
                None => None,
            };
            let transparent = palette.len() as u8;

            // palette indices of the rectangle
            indices.clear();
            indices.resize(w * h, transparent);
            if rect.is_some() {
                match exact_map {
                    Some(map) => {
                        for row in 0..h {
                            let base = (y + row) * width + x;
                            for col in 0..w {
                                let i = base + col;
                                if drawn(i, &current, &previous) {
                                    indices[row * w + col] = map.get(current[i]);
                                }
                            }
                        }
                    }
                    None => {
                        let q = quantizer.get_or_insert_with(Quantizer::new);
                        if dither {
                            dither_rect(
                                q,
                                palette,
                                &current,
                                width,
                                (x, y, w, h),
                                |i| drawn(i, &current, &previous),
                                &mut indices,
                            );
                        } else {
                            for row in 0..h {
                                let base = (y + row) * width + x;
                                for col in 0..w {
                                    let i = base + col;
                                    if drawn(i, &current, &previous) {
                                        indices[row * w + col] =
                                            q.nearest(palette, unpack(current[i]));
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // graphic control extension
            if animated || use_transparency {
                let mut packed = disposal.to_u8() << DISPOSAL_SHIFT;
                if use_transparency {
                    packed |= TRANSPARENT_COLOR_FLAG;
                }
                out.extend_from_slice(&[
                    EXTENSION_INTRODUCER,
                    GRAPHIC_CONTROL_LABEL,
                    GRAPHIC_CONTROL_BLOCK_SIZE,
                    packed,
                ]);
                out.extend_from_slice(&delay.to_le_bytes());
                out.push(if use_transparency { transparent } else { 0 });
                out.push(BLOCK_TERMINATOR);
            }
            // image descriptor
            out.push(IMAGE_SEPARATOR);
            for v in [x, y, w, h] {
                out.extend_from_slice(&(v as u16).to_le_bytes());
            }
            let entries = palette.len() + usize::from(use_transparency);
            let bits = palette_bits(entries);
            if global.is_some() {
                // no local table, not interlaced
                out.push(0);
            } else {
                out.push(COLOR_TABLE_FLAG | (bits - 1));
                write_palette(&mut out, palette, bits);
            }
            lzw.encode(&indices, bits.max(MIN_LZW_CODE_SIZE), &mut out);

            core::mem::swap(&mut previous, &mut current);
        }
        out.push(TRAILER);
        Ok(out)
    }
}

/// Number of bits for a palette of `entries` colors, at least 1
fn palette_bits(entries: usize) -> u8 {
    let mut bits = 1;
    while (1 << bits) < entries {
        bits += 1;
    }
    bits
}

/// Write `palette` padded with black to `1 << bits` entries
fn write_palette(out: &mut Vec<u8>, palette: &[[u8; 3]], bits: u8) {
    for c in palette {
        out.extend_from_slice(c);
    }
    for _ in palette.len()..1 << bits {
        out.extend_from_slice(&[0, 0, 0]);
    }
}

/// The alpha byte of a packed opaque pixel, `0xFFBBGGRR`
const OPAQUE: u32 = 0xFF00_0000;

/// A pixel as `0xFFBBGGRR`, or 0 if its alpha is below 128
#[inline(always)]
fn pack(pixel: &[u8], components: usize) -> u32 {
    let (r, g, b, a) = match components {
        1 => (pixel[0], pixel[0], pixel[0], 255),
        2 => (pixel[0], pixel[0], pixel[0], pixel[1]),
        3 => (pixel[0], pixel[1], pixel[2], 255),
        _ => (pixel[0], pixel[1], pixel[2], pixel[3]),
    };
    if a < 128 {
        0
    } else {
        OPAQUE | (u32::from(b) << 16) | (u32::from(g) << 8) | u32::from(r)
    }
}

fn to_packed(data: &[u8], components: usize, out: &mut [u32]) {
    match components {
        3 => {
            for (o, p) in out.iter_mut().zip(data.chunks_exact(3)) {
                *o = OPAQUE | (u32::from(p[2]) << 16) | (u32::from(p[1]) << 8) | u32::from(p[0]);
            }
        }
        4 => {
            for (o, p) in out.iter_mut().zip(data.chunks_exact(4)) {
                *o = if p[3] < 128 {
                    0
                } else {
                    OPAQUE | (u32::from(p[2]) << 16) | (u32::from(p[1]) << 8) | u32::from(p[0])
                };
            }
        }
        _ => {
            for (o, p) in out.iter_mut().zip(data.chunks_exact(components)) {
                *o = pack(p, components);
            }
        }
    }
}

/// The bounds `(x, y, width, height)` of the pixels for which `inside` is
/// true, or `None` if there are none
fn bounds(
    width: usize, height: usize, inside: impl Fn(usize) -> bool,
) -> Option<(usize, usize, usize, usize)> {
    let row_has = |y: usize| (y * width..(y + 1) * width).any(&inside);
    let top = (0..height).find(|&y| row_has(y))?;
    let bottom = (top..height).rev().find(|&y| row_has(y)).unwrap();
    let (mut left, mut right) = (width, 0);
    for y in top..=bottom {
        let row = y * width;
        if let Some(l) = (0..left).find(|&x| inside(row + x)) {
            left = l;
        }
        if let Some(r) = (right..width).rev().find(|&x| inside(row + x)) {
            right = r;
        }
    }
    Some((left, top, right - left + 1, bottom - top + 1))
}

/// Map the drawn pixels of a rectangle to palette indices with
/// Floyd-Steinberg dithering. Error is only carried between drawn pixels.
fn dither_rect(
    q: &mut Quantizer, palette: &[[u8; 3]], pixels: &[u32], width: usize,
    (x, y, w, h): (usize, usize, usize, usize), drawn: impl Fn(usize) -> bool, indices: &mut [u8],
) {
    // errors in sixteenths, for this row and the next, with a pixel of margin
    let mut this_row = vec![[0_i32; 3]; w + 2];
    let mut next_row = vec![[0_i32; 3]; w + 2];
    for row in 0..h {
        let base = (y + row) * width + x;
        for col in 0..w {
            let i = base + col;
            if !drawn(i) {
                continue;
            }
            let c = unpack(pixels[i]);
            let e = this_row[col + 1];
            let target = [
                (i32::from(c[0]) + e[0] / 16).clamp(0, 255),
                (i32::from(c[1]) + e[1] / 16).clamp(0, 255),
                (i32::from(c[2]) + e[2] / 16).clamp(0, 255),
            ];
            let index = q.nearest(palette, [target[0] as u8, target[1] as u8, target[2] as u8]);
            indices[row * w + col] = index;
            let p = palette[usize::from(index)];
            for k in 0..3 {
                let err = target[k] - i32::from(p[k]);
                this_row[col + 2][k] += err * 7;
                next_row[col][k] += err * 3;
                next_row[col + 1][k] += err * 5;
                next_row[col + 2][k] += err;
            }
        }
        core::mem::swap(&mut this_row, &mut next_row);
        next_row.iter_mut().for_each(|e| *e = [0; 3]);
    }
}

#[cfg(test)]
mod tests {
    use super::{bounds, palette_bits};

    #[test]
    fn palette_sizes() {
        assert_eq!(palette_bits(0), 1);
        assert_eq!(palette_bits(2), 1);
        assert_eq!(palette_bits(3), 2);
        assert_eq!(palette_bits(129), 8);
        assert_eq!(palette_bits(256), 8);
    }

    #[test]
    fn bounds_of_pixels() {
        let set = [(1, 1), (3, 2)];
        let inside = |i: usize| set.contains(&(i % 5, i / 5));
        assert_eq!(bounds(5, 4, inside), Some((1, 1, 3, 2)));
        assert_eq!(bounds(5, 4, |_| false), None);
    }
}
