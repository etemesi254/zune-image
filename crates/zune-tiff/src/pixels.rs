/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! From the strips or tiles of an image to its pixels, for all of it or a part

use alloc::borrow::Cow;
use alloc::vec::Vec;
use core::ops::Range;

use bytemuck::Pod;
use zune_core::bit_depth::BitDepth;
use zune_core::log::warn;

use crate::color::{Color, Pixels};
use crate::compression::{ChunkShape, Decompressor, Stop, StripReader};
use crate::enums::{Compression, Predictor, SampleFormat};
use crate::errors::TiffDecoderErrors;
use crate::image::Image;
use crate::samples::{f16_to_f32, f24_to_f32, storage_bytes, RowReader};

/// A part of an image, in pixels
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct Region {
    /// Distance from the left side
    pub x: usize,
    /// Distance from the top
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// What to make of the samples
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum Output {
    /// An image of this depth
    Image(BitDepth),
    /// The samples as they are stored
    Samples,
}

/// Memory reused from one strip or tile to the next
#[derive(Default)]
pub(crate) struct Scratch {
    decompressor: Decompressor,
    /// Decompressed chunks, one for each plane
    chunks: Vec<Vec<u8>>,
    /// A row of samples of one plane
    plane: Vec<u8>,
    /// A row of samples of all planes
    row: Vec<u8>,
    predictor: Vec<u8>,
    /// The pixels of a band, before they are split into components
    band: Vec<u8>,
}

/// Where the pixels of a band go
pub(crate) enum Target<'o> {
    /// All components of a pixel next to each other
    Pixels(&'o mut [u8]),
    /// A buffer for each component
    Components(Vec<&'o mut [u8]>),
}

/// What became of a band
#[derive(Copy, Clone, Default)]
pub(crate) struct Progress {
    /// There was something to decode
    pub tried: bool,
    /// Some of it could be
    pub decoded: bool,
}

/// How to decode a region. The image is decoded in bands: all strips or tiles
/// with the same vertical position.
pub(crate) struct Plan<'a> {
    image: &'a Image,
    region: Region,
    output: Output,
    /// The planes that are decoded, all of them or a single one
    planes: Range<usize>,
    /// What to do with the samples of these planes
    color: Cow<'a, Color>,
    /// Bits of the samples of these planes, one for each sample of a pixel
    bits: &'a [u8],
    /// One for each plane
    readers: Vec<RowReader<'a>>,
    /// Bytes per sample before the conversion to pixels
    storage: usize,
    /// Bytes per pixel of the result
    pixel_bytes: usize,
    /// Strips can be decompressed to where they belong in the result
    direct: bool,
    strict: bool,
}

impl<'a> Plan<'a> {
    pub fn new(
        image: &'a Image, region: Region, output: Output, strict: bool,
    ) -> Result<Plan<'a>, TiffDecoderErrors> {
        let planes = 0..image.info.chunks.planes;
        let color = Cow::Borrowed(&image.color);
        Plan::for_planes(image, region, output, strict, planes, color)
    }

    /// A plan for each component, which decodes it as if it was an image of its
    /// own. `None` if the image doesn't have the components in separate planes.
    pub fn for_components(
        image: &'a Image, region: Region, depth: BitDepth, strict: bool,
    ) -> Result<Option<Vec<Plan<'a>>>, TiffDecoderErrors> {
        let Color::Direct(direct) = &image.color else {
            return Ok(None);
        };
        if !image.info.planar || image.is_subsampled() {
            return Ok(None);
        }
        let output = Output::Image(depth);
        direct
            .components()
            .map(|(plane, color)| {
                let color = Cow::Owned(Color::Direct(color));
                Plan::for_planes(image, region, output, strict, plane..plane + 1, color)
            })
            .collect::<Result<_, _>>()
            .map(Some)
    }

    fn for_planes(
        image: &'a Image, region: Region, output: Output, strict: bool, planes: Range<usize>,
        color: Cow<'a, Color>,
    ) -> Result<Plan<'a>, TiffDecoderErrors> {
        let info = &image.info;
        Decompressor::supports(info.compression)?;

        let bits = image
            .info
            .bits_per_sample
            .iter()
            .copied()
            .max()
            .unwrap_or(1);
        let unsupported = || TiffDecoderErrors::UnsupportedSamples(bits, info.sample_format);
        let eight = image.uniform_bits() == Some(8);
        let works = match info.compression {
            Compression::CcittRle
            | Compression::CcittRleW
            | Compression::Fax3
            | Compression::Fax4 => {
                image.uniform_bits() == Some(1) && (info.planar || info.samples_per_pixel == 1)
            }
            Compression::Jpeg | Compression::OldJpeg => eight,
            _ => eight || !image.is_subsampled(),
        };
        let mixed_floats =
            info.sample_format == SampleFormat::Float && image.uniform_bits().is_none();
        if !works || mixed_floats {
            return Err(unsupported());
        }

        let inside = |start: usize, length: usize, limit: usize| {
            length > 0 && start.checked_add(length).is_some_and(|end| end <= limit)
        };
        if !inside(region.x, region.width, info.width)
            || !inside(region.y, region.height, info.height)
        {
            return Err(TiffDecoderErrors::InvalidRegion);
        }

        // the samples of a pixel that are in these planes
        let sample_bits = if info.planar {
            &info.bits_per_sample[planes.clone()]
        } else {
            &info.bits_per_sample[..]
        };
        let samples = sample_bits.len();
        let readers = planes
            .clone()
            .map(|plane| RowReader::new(image, plane))
            .collect::<Result<Vec<_>, _>>()?;
        let storage = storage_bytes(bits);
        let pixel_bytes = match output {
            Output::Image(depth) => {
                let components = match &*color {
                    Color::Direct(direct) => direct.num_components(),
                    _ => image.colorspace.num_components(),
                };
                components * depth.size_of()
            }
            Output::Samples => samples * sample_size(bits, info.sample_format),
        };
        let unchanged = match (output, &*color) {
            (Output::Image(depth), Color::Direct(direct)) => {
                direct.is_identity(samples)
                    && match depth {
                        BitDepth::Float32 => {
                            info.sample_format == SampleFormat::Float && storage == 4
                        }
                        _ => true,
                    }
            }
            (Output::Image(_), _) => false,
            (Output::Samples, _) => storage == sample_size(bits, info.sample_format),
        };
        let direct = unchanged
            && readers.len() == 1
            && !image.is_subsampled()
            && readers[0].is_in_place()
            && info.chunks.width == info.width
            && region.width == info.width;

        Ok(Plan {
            image,
            region,
            output,
            planes,
            color,
            bits: sample_bits,
            readers,
            storage,
            pixel_bytes,
            direct,
            strict,
        })
    }

    /// Size of the result in bytes
    pub fn output_bytes(&self) -> Option<usize> {
        self.region
            .width
            .checked_mul(self.region.height)?
            .checked_mul(self.pixel_bytes)
    }

    /// The bands that have a part of the region
    pub fn bands(&self) -> Range<usize> {
        let height = self.image.info.chunks.height;
        let end = self.region.y + self.region.height;
        self.region.y / height..end.div_ceil(height)
    }

    /// Size of what a band adds to the result, in bytes
    pub fn band_bytes(&self, band: usize) -> usize {
        self.rows(band).len() * self.region.width * self.pixel_bytes
    }

    /// The rows of the region that are in a band, counted from the top of the
    /// band
    pub fn rows(&self, band: usize) -> Range<usize> {
        let height = self.image.info.chunks.height;
        let top = band * height;
        let start = self.region.y.max(top);
        let end = (self.region.y + self.region.height).min(top.saturating_add(height));
        start - top..end - top
    }

    fn columns(&self) -> Range<usize> {
        let width = self.image.info.chunks.width;
        let end = self.region.x + self.region.width;
        self.region.x / width..end.div_ceil(width)
    }

    /// Numbers of the strips or tiles needed for a band, in the order
    /// [`decode_band`](Self::decode_band) wants them
    pub fn chunks_of(&self, band: usize) -> impl Iterator<Item = usize> {
        let chunks = self.image.info.chunks;
        let planes = self.planes.clone();
        self.columns().flat_map(move |column| {
            planes
                .clone()
                .map(move |plane| (plane * chunks.down + band) * chunks.across + column)
        })
    }

    /// Decode one band. `data` has the compressed strips or tiles, empty if the
    /// file has none. `out` is the band's part of the result, all of
    /// which is written.
    pub fn decode_band(
        &self, band: usize, data: &mut [Vec<u8>], out: &mut [u8], scratch: &mut Scratch,
    ) -> Result<Progress, TiffDecoderErrors> {
        let image = self.image;
        let planes = self.planes.len();
        let stored_rows = image.chunk_rows(band);
        let mut progress = Progress::default();

        if self.direct && image.chunk_bytes(self.planes.start, stored_rows) == Some(out.len()) {
            let shape = self.shape(self.planes.start, stored_rows);
            let decoded = self.decompress(shape, &mut data[0], out, &mut scratch.decompressor)?;
            progress.add(decoded);
            if decoded == Some(true) {
                self.finish_direct(out, scratch);
            }
            return Ok(progress);
        }

        scratch.chunks.resize_with(planes, Vec::new);
        for (column, data) in self.columns().zip(data.chunks_mut(planes)) {
            for (index, data) in data.iter_mut().enumerate() {
                let plane = self.planes.start + index;
                let size = image
                    .chunk_bytes(plane, stored_rows)
                    .ok_or(TiffDecoderErrors::OverflowError("strip or tile size"))?;
                let chunk = &mut scratch.chunks[index];
                chunk.resize(size, 0);
                let shape = self.shape(plane, stored_rows);
                let decoded = self.decompress(shape, data, chunk, &mut scratch.decompressor)?;
                progress.add(decoded);
            }
            self.copy_chunk(band, column, out, scratch);
        }
        Ok(progress)
    }

    /// Let `decode` write the pixels of a band, and split them into the buffers
    /// of `out`, one for each component
    pub fn split_band<F>(
        &self, band: usize, out: &mut [&mut [u8]], scratch: &mut Scratch, decode: F,
    ) -> Result<Progress, TiffDecoderErrors>
    where
        F: FnOnce(&mut [u8], &mut Scratch) -> Result<Progress, TiffDecoderErrors>,
    {
        let mut pixels = core::mem::take(&mut scratch.band);
        pixels.resize(self.band_bytes(band), 0);
        let progress = decode(&mut pixels, scratch);
        split_components(&pixels, out, self.pixel_bytes / out.len());
        scratch.band = pixels;
        progress
    }

    /// Turn decompressed rows that are in their final place into samples
    fn finish_direct(&self, out: &mut [u8], scratch: &mut Scratch) {
        if self.storage == 1 && self.image.info.predictor == Predictor::None {
            return;
        }
        for row in out.chunks_exact_mut(self.image.row_bytes(self.planes.start)) {
            self.readers[0].read_in_place(row, &mut scratch.predictor);
        }
    }

    /// Where in the file the rows of a band are, if reading them from there is
    /// all there is to do, except for their byte order
    pub fn uncompressed_rows(&self, band: usize) -> Option<u64> {
        let image = self.image;
        if image.low_bit_first || image.info.compression != Compression::None {
            return None;
        }
        let (offset, length) = self.direct_chunk(band)?;
        (length >= self.band_bytes(band) as u64).then_some(offset)
    }

    /// Where in the file the one strip of a band is and how long, if its rows
    /// decompress to where they belong in the result
    fn direct_chunk(&self, band: usize) -> Option<(u64, u64)> {
        // only the first rows of a band can be in the region, which is fine
        if !self.direct || self.rows(band).start != 0 {
            return None;
        }
        // whole rows, so there is only one chunk
        self.image.chunk_location(self.chunks_of(band).next()?)
    }

    /// Finish rows read from where [`uncompressed_rows`](Self::uncompressed_rows)
    /// says. `read` is how many bytes there were.
    pub fn finish_uncompressed(
        &self, read: usize, out: &mut [u8], scratch: &mut Scratch,
    ) -> Result<Progress, TiffDecoderErrors> {
        if read < out.len() && self.strict {
            return Err(TiffDecoderErrors::Truncated);
        }
        out[read..].fill(0);
        self.finish_direct(out, scratch);
        Ok(Progress {
            tried: true,
            decoded: read > 0,
        })
    }

    /// Let `reader` start with the rows of a band, if they can be decompressed a
    /// few at a time to where they belong in the result. Returns whether they
    /// can.
    pub fn start_strip(&self, band: usize, reader: &mut StripReader) -> bool {
        let image = self.image;
        if !StripReader::supports(image.info.compression) {
            return false;
        }
        let Some((offset, length)) = self.direct_chunk(band) else {
            return false;
        };
        reader.start(image, offset, length, self.band_bytes(band));
        true
    }

    /// Finish rows from a [`StripReader`], which wrote `written` bytes of them
    /// and stopped for the reason `stop`
    pub fn finish_rows(
        &self, written: usize, stop: Stop, out: &mut [u8], scratch: &mut Scratch
    ) -> Result<Progress, TiffDecoderErrors> {
        self.fill_missing(written, stop, out)?;
        if written > 0 {
            self.finish_direct(out, scratch);
        }
        Ok(Progress {
            tried:   true,
            decoded: written > 0
        })
    }

    fn shape(&self, plane: usize, rows: usize) -> ChunkShape {
        let info = &self.image.info;
        let (h, v) = if plane > 0 { self.image.subsampling } else { (1, 1) };
        ChunkShape {
            width: info.chunks.width.div_ceil(h),
            rows: rows.div_ceil(v),
            samples: if info.planar { 1 } else { info.samples_per_pixel },
            keep_ycbcr: self.output == Output::Samples || matches!(*self.color, Color::YCbCr(_)),
        }
    }

    /// Decompress one strip or tile to `out`, with zeros for what is missing.
    /// Returns whether anything was decoded, `None` if there was nothing to.
    fn decompress(
        &self, shape: ChunkShape, data: &mut [u8], out: &mut [u8], decompressor: &mut Decompressor,
    ) -> Result<Option<bool>, TiffDecoderErrors> {
        if data.is_empty() {
            out.fill(0);
            return Ok(None);
        }
        let (written, stop) = decompressor.decompress(self.image, shape, data, out);
        self.fill_missing(written, stop, out)?;
        Ok(Some(written > 0))
    }

    /// Put zeros after the first `written` bytes of `out`, where decompressing
    /// stopped for the reason `stop`. An error in strict mode, if it stopped
    /// before `out` was full.
    fn fill_missing(
        &self, written: usize, stop: Stop, out: &mut [u8]
    ) -> Result<(), TiffDecoderErrors> {
        out[written..].fill(0);
        match stop {
            Stop::Full => {}
            Stop::Corrupt(reason) if self.strict => {
                return Err(TiffDecoderErrors::Corrupt(reason));
            }
            Stop::EndOfData if self.strict => return Err(TiffDecoderErrors::Truncated),
            Stop::Corrupt(_) | Stop::EndOfData => {
                warn!(
                    "Only {written} of {} bytes could be decoded: {stop:?}",
                    out.len()
                );
            }
        }
        Ok(())
    }

    /// Convert the decompressed chunk in `scratch` and copy the part inside the
    /// region to `out`
    fn copy_chunk(&self, band: usize, column: usize, out: &mut [u8], scratch: &mut Scratch) {
        let image = self.image;
        let info = &image.info;
        let width = info.chunks.width;
        let samples = self.bits.len();
        let pixel = samples * self.storage;

        // part of the chunk, and where it is in the region
        let left = column * width;
        let start = self.region.x.max(left);
        let end = (self.region.x + self.region.width).min(left.saturating_add(width));
        let (from, to) = (start - left, end - left);
        let at = (start - self.region.x) * self.pixel_bytes;
        let length = (end - start) * self.pixel_bytes;

        scratch.row.resize(width * pixel, 0);
        let rows = self.rows(band);
        let out_rows = out.chunks_exact_mut(self.region.width * self.pixel_bytes);
        for (y, out) in rows.zip(out_rows) {
            let row: &[u8] = if image.is_subsampled() {
                self.upsample(y, &scratch.chunks, &mut scratch.row);
                &scratch.row
            } else if self.planes.len() > 1 {
                scratch.plane.resize(width * self.storage, 0);
                for (plane, chunk) in scratch.chunks.iter_mut().enumerate() {
                    let bytes = image.row_bytes(plane);
                    let stored = &mut chunk[y * bytes..][..bytes];
                    self.readers[plane].read(stored, &mut scratch.plane, &mut scratch.predictor);
                    interleave(
                        &scratch.plane,
                        &mut scratch.row,
                        plane,
                        samples,
                        self.storage,
                    );
                }
                &scratch.row
            } else {
                let bytes = image.row_bytes(self.planes.start);
                let stored = &mut scratch.chunks[0][y * bytes..][..bytes];
                if self.readers[0].is_in_place() {
                    self.readers[0].read_in_place(stored, &mut scratch.predictor);
                    stored
                } else {
                    self.readers[0].read(stored, &mut scratch.row, &mut scratch.predictor);
                    &scratch.row
                }
            };
            let pixels = Pixels {
                data: &row[from * pixel..to * pixel],
                bits: self.bits,
                storage: self.storage,
                format: info.sample_format,
            };
            let out = &mut out[at..at + length];
            match self.output {
                Output::Image(depth) => self.color.convert(pixels, depth, out),
                Output::Samples => copy_samples(pixels, out),
            }
        }
    }

    /// Fill `row` with the YCbCr pixels of row `y`, repeating the chroma
    /// samples
    fn upsample(&self, y: usize, chunks: &[Vec<u8>], row: &mut [u8]) {
        let (h, v) = self.image.subsampling;
        let width = self.image.info.chunks.width;
        let units = width.div_ceil(h);
        if let [luma, cb, cr, ..] = chunks {
            let luma = &luma[y * width..][..width];
            let start = y / v * units;
            let (cb, cr) = (&cb[start..][..units], &cr[start..][..units]);
            for (x, (pixel, &luma)) in row.chunks_exact_mut(3).zip(luma).enumerate() {
                pixel.copy_from_slice(&[luma, cb[x / h], cr[x / h]]);
            }
        } else {
            // each unit has all its luma samples, then Cb and Cr
            let unit = h * v + 2;
            let units = &chunks[0][y / v * units * unit..];
            for (pixels, unit) in row.chunks_mut(h * 3).zip(units.chunks_exact(unit)) {
                let luma = &unit[y % v * h..];
                for (pixel, &luma) in pixels.chunks_exact_mut(3).zip(luma) {
                    pixel.copy_from_slice(&[luma, unit[h * v], unit[h * v + 1]]);
                }
            }
        }
    }
}

impl Progress {
    /// Add the result of [`Plan::decompress`]
    fn add(&mut self, decoded: Option<bool>) {
        self.tried |= decoded.is_some();
        self.decoded |= decoded == Some(true);
    }

    pub fn merge(&mut self, other: Progress) {
        self.tried |= other.tried;
        self.decoded |= other.decoded;
    }

    /// An error if there was something to decode, but none of it could be
    pub fn check(self) -> Result<(), TiffDecoderErrors> {
        if self.tried && !self.decoded {
            return Err(TiffDecoderErrors::Corrupt("nothing could be decoded"));
        }
        Ok(())
    }
}

/// Bytes a sample takes in [`TiffSamples`](crate::TiffSamples)
const fn sample_size(bits: u8, format: SampleFormat) -> usize {
    match (format, bits) {
        (SampleFormat::Float, 16) => 4,
        _ => storage_bytes(bits),
    }
}

fn copy_samples(pixels: Pixels, out: &mut [u8]) {
    let bits = pixels.bits[0];
    match (pixels.format, bits) {
        (SampleFormat::Float, 16) => {
            for (o, i) in out.chunks_exact_mut(4).zip(pixels.data.chunks_exact(2)) {
                let v = f16_to_f32(u16::from_ne_bytes([i[0], i[1]]));
                o.copy_from_slice(&v.to_ne_bytes());
            }
        }
        (SampleFormat::Float, 24) => {
            for (o, i) in out.chunks_exact_mut(4).zip(pixels.data.chunks_exact(4)) {
                let v = f24_to_f32(u32::from_ne_bytes([i[0], i[1], i[2], i[3]]));
                o.copy_from_slice(&v.to_ne_bytes());
            }
        }
        _ => out.copy_from_slice(pixels.data),
    }
}

/// Put the samples of one plane at their place in whole pixels
fn interleave(plane: &[u8], row: &mut [u8], index: usize, samples: usize, size: usize) {
    if size == 1 {
        for (pixel, &v) in row.chunks_exact_mut(samples).zip(plane) {
            pixel[index] = v;
        }
        return;
    }
    let at = index * size..(index + 1) * size;
    for (pixel, v) in row
        .chunks_exact_mut(samples * size)
        .zip(plane.chunks_exact(size))
    {
        pixel[at.clone()].copy_from_slice(v);
    }
}

/// Split whole pixels into a buffer for each component, with samples of `size`
/// bytes
fn split_components(pixels: &[u8], out: &mut [&mut [u8]], size: usize) {
    match size {
        1 => split_samples::<1>(pixels, out),
        2 => split_samples::<2>(pixels, out),
        _ => split_samples::<4>(pixels, out),
    }
}

fn split_samples<const SIZE: usize>(pixels: &[u8], out: &mut [&mut [u8]])
where
    [u8; SIZE]: Pod,
{
    match out.len() {
        2 => split_pixels::<SIZE, 2>(pixels, out),
        3 => split_pixels::<SIZE, 3>(pixels, out),
        4 => split_pixels::<SIZE, 4>(pixels, out),
        components => {
            let pixels = pixels.chunks_exact(components * SIZE);
            for (component, out) in out.iter_mut().enumerate() {
                for (o, p) in out.chunks_exact_mut(SIZE).zip(pixels.clone()) {
                    o.copy_from_slice(&p[component * SIZE..][..SIZE]);
                }
            }
        }
    }
}

/// Pixels split at a time. A fixed number lets the compiler use vector
/// instructions, which halves the time
const BLOCK: usize = 16;

fn split_pixels<const SIZE: usize, const COMPONENTS: usize>(pixels: &[u8], out: &mut [&mut [u8]])
where
    [u8; SIZE]: Pod,
    [[u8; SIZE]; COMPONENTS]: Pod,
{
    let pixels: &[[[u8; SIZE]; COMPONENTS]] = bytemuck::cast_slice(pixels);
    let whole = pixels.len() / BLOCK * BLOCK;
    let (blocks, rest) = pixels.split_at(whole);
    for (index, block) in blocks.chunks_exact(BLOCK).enumerate() {
        let block: &[[[u8; SIZE]; COMPONENTS]; BLOCK] = block.try_into().unwrap();
        for (component, out) in out.iter_mut().enumerate() {
            let out: &mut [[u8; SIZE]] = bytemuck::cast_slice_mut(out);
            let out = &mut out[index * BLOCK..][..BLOCK];
            let out: &mut [[u8; SIZE]; BLOCK] = out.try_into().unwrap();
            for (o, pixel) in out.iter_mut().zip(block) {
                *o = pixel[component];
            }
        }
    }
    for (component, out) in out.iter_mut().enumerate() {
        let out: &mut [[u8; SIZE]] = bytemuck::cast_slice_mut(out);
        for (o, pixel) in out[whole..].iter_mut().zip(rest) {
            *o = pixel[component];
        }
    }
}
