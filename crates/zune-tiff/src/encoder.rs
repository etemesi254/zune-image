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
use zune_core::log::trace;
use zune_core::options::EncoderOptions;
use zune_inflate::{DeflateEncoder, DeflateEncodingOptions};

use crate::compression::{lzw, packbits};
use crate::enums::{Alpha, Compression, Photometric, Predictor, SampleFormat};
use crate::errors::TiffEncoderErrors;
use crate::ifd::{TagValue, BIG_VERSION, CLASSIC_VERSION};
use crate::samples::TiffSamples;
use crate::tags;

/// Strips get as many rows as fit in this many bytes, and at least one.
/// Smaller strips can be read and decoded in smaller pieces, larger ones
/// compress a little better.
const STRIP_BYTES: usize = 1 << 18;
/// What fits in an entry of a directory, instead of an offset to it
const CLASSIC_INLINE: usize = 4;
const BIG_INLINE: usize = 8;

/// Tags the encoder writes itself
const RESERVED: [u16; 19] = [
    tags::NEW_SUBFILE_TYPE,
    tags::IMAGE_WIDTH,
    tags::IMAGE_LENGTH,
    tags::BITS_PER_SAMPLE,
    tags::COMPRESSION,
    tags::PHOTOMETRIC_INTERPRETATION,
    tags::FILL_ORDER,
    tags::STRIP_OFFSETS,
    tags::SAMPLES_PER_PIXEL,
    tags::ROWS_PER_STRIP,
    tags::STRIP_BYTE_COUNTS,
    tags::PLANAR_CONFIGURATION,
    tags::PREDICTOR,
    tags::TILE_WIDTH,
    tags::TILE_LENGTH,
    tags::TILE_OFFSETS,
    tags::TILE_BYTE_COUNTS,
    tags::EXTRA_SAMPLES,
    tags::SAMPLE_FORMAT,
];

/// A TIFF encoder.
///
/// Encodes Luma, LumaA, RGB, RGBA, CMYK and multi-band images with 8 bit,
/// 16 bit or float samples, and any [`TiffSamples`], one or more per file.
///
/// Images are compressed with Deflate unless
/// [`set_compression`](Self::set_compression) says otherwise, at the level
/// given by [`EncoderOptions::effort`]. Files that need it are written as
/// BigTIFF.
///
/// # Example
/// ```
/// use zune_core::bit_depth::BitDepth;
/// use zune_core::colorspace::ColorSpace;
/// use zune_core::options::EncoderOptions;
/// use zune_tiff::{tags, Compression, TagValue, TiffEncoder};
///
/// let pixels = [0_u8; 20 * 10 * 3];
/// let options = EncoderOptions::new(20, 10, ColorSpace::RGB, BitDepth::Eight);
///
/// let mut encoder = TiffEncoder::new(&pixels, options);
/// encoder.set_compression(Compression::Lzw);
/// encoder
///     .set_tag(tags::SOFTWARE, TagValue::Ascii("my program".into()))
///     .unwrap();
/// let mut out = Vec::new();
/// encoder.encode(&mut out).unwrap();
/// ```
pub struct TiffEncoder<'a> {
    pages: Vec<Page<'a>>,
    options: EncoderOptions,
    compression: Compression,
    predictor: bool,
    big: bool,
}

/// One page, with its samples as bytes in native order
struct Page<'a> {
    data: &'a [u8],
    width: usize,
    height: usize,
    colorspace: ColorSpace,
    /// Bits per sample, or the depth there is no size for
    bits: Result<u8, BitDepth>,
    format: SampleFormat,
    alpha: Alpha,
    tags: Vec<(u16, TagValue)>,
}

impl<'a> Page<'a> {
    fn new(data: &'a [u8], options: EncoderOptions) -> Page<'a> {
        let (bits, format) = match options.depth() {
            BitDepth::Eight => (Ok(8), SampleFormat::Uint),
            BitDepth::Sixteen => (Ok(16), SampleFormat::Uint),
            BitDepth::Float32 => (Ok(32), SampleFormat::Float),
            depth => (Err(depth), SampleFormat::Uint),
        };
        Page {
            data,
            width: options.width(),
            height: options.height(),
            colorspace: options.colorspace(),
            bits,
            format,
            alpha: Alpha::Straight,
            tags: Vec::new(),
        }
    }

    fn from_samples(
        samples: &'a TiffSamples, width: usize, height: usize, colorspace: ColorSpace,
    ) -> Page<'a> {
        let (bits, format) = samples.sample_type();
        Page {
            data: samples.as_bytes(),
            width,
            height,
            colorspace,
            bits: Ok(bits),
            format,
            alpha: Alpha::Straight,
            tags: Vec::new(),
        }
    }
}

/// A page ready to be written
struct EncodedPage {
    /// Sorted by tag, as the format requires
    entries: Vec<(u16, TagValue)>,
    strips: Vec<Vec<u8>>,
}

impl<'a> TiffEncoder<'a> {
    /// Create an encoder for one image.
    ///
    /// `data` has the samples of all pixels, the samples of a pixel next to
    /// each other. Samples of more than a byte are in native byte order, for
    /// example from `bytemuck::cast_slice`. `options` says what they are, sets
    /// the compression level and the number of threads.
    ///
    /// # Panics
    /// If the height in `options` is 0, see [`EncoderOptions::height`]
    pub fn new(data: &'a [u8], options: EncoderOptions) -> TiffEncoder<'a> {
        TiffEncoder::with_page(Page::new(data, options), options)
    }

    /// Create an encoder for samples of any type
    pub fn new_with_samples(
        samples: &'a TiffSamples, width: usize, height: usize, colorspace: ColorSpace,
    ) -> TiffEncoder<'a> {
        let page = Page::from_samples(samples, width, height, colorspace);
        TiffEncoder::with_page(page, EncoderOptions::default())
    }

    fn with_page(page: Page<'a>, options: EncoderOptions) -> TiffEncoder<'a> {
        TiffEncoder {
            pages: vec![page],
            options,
            compression: Compression::Deflate,
            predictor: true,
            big: false,
        }
    }

    /// Change the compression level and the number of threads. The size and
    /// type of pages that were added do not change
    pub fn set_options(&mut self, options: EncoderOptions) {
        self.options = options;
    }

    /// Set the compression of all pages: [`None`](Compression::None),
    /// [`PackBits`](Compression::PackBits), [`Lzw`](Compression::Lzw) or
    /// [`Deflate`](Compression::Deflate), the default
    pub fn set_compression(&mut self, compression: Compression) {
        self.compression = compression;
    }

    /// Whether to store differences between pixels with the compressions that
    /// allow it, LZW and Deflate. This is on by default, and makes photos
    /// smaller. Drawings can get larger
    pub fn set_predictor(&mut self, yes: bool) {
        self.predictor = yes;
    }

    /// Write a BigTIFF even if the file is small enough to do without
    pub fn set_big_tiff(&mut self, yes: bool) {
        self.big = yes;
    }

    /// Add a page after the others, see [`new`](Self::new)
    pub fn add_page(&mut self, data: &'a [u8], options: EncoderOptions) {
        self.pages.push(Page::new(data, options));
    }

    /// Add a page after the others, see
    /// [`new_with_samples`](Self::new_with_samples)
    pub fn add_samples(
        &mut self, samples: &'a TiffSamples, width: usize, height: usize, colorspace: ColorSpace,
    ) {
        let page = Page::from_samples(samples, width, height, colorspace);
        self.pages.push(page);
    }

    fn last_page(&mut self) -> &mut Page<'a> {
        // there is always one
        self.pages.last_mut().unwrap()
    }

    /// Say how the colors of the page added last relate to its alpha channel,
    /// [`Straight`](Alpha::Straight) unless this is used
    pub fn set_alpha(&mut self, alpha: Alpha) {
        self.last_page().alpha = alpha;
    }

    /// Set the ICC color profile of the page added last
    pub fn set_icc_profile(&mut self, icc: &[u8]) {
        let value = TagValue::Undefined(icc.to_vec());
        self.last_page().set_tag(tags::ICC_PROFILE, value);
    }

    /// Set a tag of the page added last, replacing an earlier value.
    ///
    /// # Errors
    /// If it is a tag that describes how the image is stored, the encoder
    /// writes these itself
    pub fn set_tag(&mut self, tag: u16, value: TagValue) -> Result<(), TiffEncoderErrors> {
        if RESERVED.contains(&tag) {
            return Err(TiffEncoderErrors::ReservedTag(tag));
        }
        self.last_page().set_tag(tag, value);
        Ok(())
    }

    /// Encode all pages and write them to `sink`. Returns the number of bytes
    /// written.
    pub fn encode<T: ZByteWriterTrait>(&self, sink: T) -> Result<usize, TiffEncoderErrors> {
        let mut pages = Vec::with_capacity(self.pages.len());
        for page in &self.pages {
            pages.push(self.encode_page(page)?);
        }

        let big = self.big || file_size(&pages, true) > u64::from(u32::MAX);
        trace!("BigTIFF: {big}");
        let mut writer = ZWriter::new(sink);
        writer
            .reserve(usize::try_from(file_size(&pages, big)).unwrap_or(0))
            .map_err(TiffEncoderErrors::IoErrors)?;

        writer.write_all(b"II")?;
        let mut offset = if big {
            writer.write_all(&BIG_VERSION.to_le_bytes())?;
            // size of offsets and a constant
            writer.write_all(&[8, 0, 0, 0])?;
            writer.write_all(&16_u64.to_le_bytes())?;
            16
        } else {
            writer.write_all(&CLASSIC_VERSION.to_le_bytes())?;
            writer.write_all(&8_u32.to_le_bytes())?;
            8
        };
        let count = pages.len();
        for (i, page) in pages.iter_mut().enumerate() {
            offset = write_page(&mut writer, page, offset, big, i + 1 == count)?;
        }
        Ok(writer.bytes_written())
    }

    fn encode_page(&self, page: &Page) -> Result<EncodedPage, TiffEncoderErrors> {
        let (width, height) = (page.width, page.height);
        let sides = u32::try_from(width).ok().zip(u32::try_from(height).ok());
        let Some((stored_width, stored_height)) = sides.filter(|_| width != 0 && height != 0)
        else {
            return Err(TiffEncoderErrors::InvalidDimensions(width, height));
        };
        let bits = page.bits.map_err(TiffEncoderErrors::UnsupportedDepth)?;

        let samples = page.colorspace.num_components();
        let (photometric, extra) = match page.colorspace {
            ColorSpace::Luma => (Photometric::BlackIsZero, 0),
            ColorSpace::LumaA => (Photometric::BlackIsZero, 1),
            ColorSpace::RGB => (Photometric::Rgb, 0),
            ColorSpace::RGBA => (Photometric::Rgb, 1),
            ColorSpace::CMYK => (Photometric::Separated, 0),
            ColorSpace::MultiBand(_) if samples <= usize::from(u16::MAX) => {
                (Photometric::BlackIsZero, samples - 1)
            }
            c => return Err(TiffEncoderErrors::UnsupportedColorspace(c)),
        };
        let pixel_bytes = samples * usize::from(bits / 8);
        let expected = width
            .checked_mul(height)
            .and_then(|pixels| pixels.checked_mul(pixel_bytes))
            .ok_or(TiffEncoderErrors::InvalidDimensions(width, height))?;
        if page.data.len() != expected {
            return Err(TiffEncoderErrors::WrongBufferSize(
                expected,
                page.data.len(),
            ));
        }

        let predictor = match (self.compression, page.format) {
            _ if !self.predictor => Predictor::None,
            (Compression::Lzw | Compression::Deflate, SampleFormat::Float) => {
                Predictor::FloatingPoint
            }
            (Compression::Lzw | Compression::Deflate, _) => Predictor::Horizontal,
            (Compression::None | Compression::PackBits, _) => Predictor::None,
            (c, _) => return Err(TiffEncoderErrors::UnsupportedCompression(c)),
        };
        let row_bytes = width * pixel_bytes;
        let rows_per_strip = (STRIP_BYTES / row_bytes).clamp(1, height);
        let strips = StripEncoder {
            compression: self.compression,
            predictor,
            level: self.options.effort(),
            samples,
            sample_bytes: usize::from(bits / 8),
            row_bytes,
        }
        .encode_all(page.data, rows_per_strip, self.options.num_threads());

        let mut entries = page.tags.clone();
        let short = |v: u16| TagValue::Short(vec![v]);
        let long = |v: u32| TagValue::Long(vec![v]);
        entries.extend([
            (tags::IMAGE_WIDTH, long(stored_width)),
            (tags::IMAGE_LENGTH, long(stored_height)),
            (
                tags::BITS_PER_SAMPLE,
                TagValue::Short(vec![u16::from(bits); samples]),
            ),
            (tags::COMPRESSION, short(self.compression.to_u16())),
            (
                tags::PHOTOMETRIC_INTERPRETATION,
                short(photometric.to_u16()),
            ),
            (tags::SAMPLES_PER_PIXEL, short(samples as u16)),
            (tags::ROWS_PER_STRIP, long(rows_per_strip as u32)),
            (tags::PLANAR_CONFIGURATION, short(1)),
            (
                tags::SAMPLE_FORMAT,
                TagValue::Short(vec![page.format.to_u16(); samples]),
            ),
        ]);
        if self.pages.len() > 1 {
            entries.push((tags::NEW_SUBFILE_TYPE, long(2)));
        }
        if predictor != Predictor::None {
            entries.push((tags::PREDICTOR, short(predictor.to_u16())));
        }
        if extra > 0 {
            let kind = match page.alpha {
                _ if !page.colorspace.has_alpha() => 0,
                Alpha::None => 0,
                Alpha::Premultiplied => 1,
                Alpha::Straight => 2,
            };
            entries.push((tags::EXTRA_SAMPLES, TagValue::Short(vec![kind; extra])));
        }
        Ok(EncodedPage { entries, strips })
    }
}

impl Page<'_> {
    fn set_tag(&mut self, tag: u16, value: TagValue) {
        self.tags.retain(|(t, _)| *t != tag);
        self.tags.push((tag, value));
    }
}

/// Rounded up to even, values and directories start on even offsets
const fn even(size: u64) -> u64 {
    size + (size & 1)
}

/// The size of the file, if offsets have 64 bits (`big`) or 32
fn file_size(pages: &[EncodedPage], big: bool) -> u64 {
    let header = if big { 16 } else { 8 };
    pages.iter().fold(header, |size, page| {
        let strips: u64 = page.strips.iter().map(|s| even(s.len() as u64)).sum();
        size + directory_size(page, big) + strips
    })
}

/// Size of the directory of a page and of the values it points to
fn directory_size(page: &EncodedPage, big: bool) -> u64 {
    let offsets = page.strips.len() as u64 * if big { 8 } else { 4 };
    let inline = if big { BIG_INLINE } else { CLASSIC_INLINE } as u64;
    let outside = |size: u64| if size > inline { even(size) } else { 0 };
    let values: u64 = page
        .entries
        .iter()
        .map(|(_, value)| outside(value.to_le_bytes().2.len() as u64))
        .sum();
    // the two entries about strips are added when writing
    let entries = page.entries.len() as u64 + 2;
    let table = if big { 8 + entries * 20 + 8 } else { 2 + entries * 12 + 4 };
    table + values + 2 * outside(offsets)
}

/// Write the directory of a page and then its strips, starting at `offset`.
/// Returns the offset after them.
fn write_page<T: ZByteWriterTrait>(
    writer: &mut ZWriter<T>, page: &mut EncodedPage, offset: u64, big: bool, last: bool,
) -> Result<u64, TiffEncoderErrors> {
    let number = |v: u64| {
        let bytes = v.to_le_bytes();
        if big {
            bytes.to_vec()
        } else {
            bytes[..4].to_vec()
        }
    };
    let numbers = |v: Vec<u64>| {
        if big {
            TagValue::Long8(v)
        } else {
            TagValue::Long(v.into_iter().map(|v| v as u32).collect())
        }
    };

    let mut end = offset + directory_size(page, big);
    let mut offsets = Vec::with_capacity(page.strips.len());
    for strip in &page.strips {
        offsets.push(end);
        end += even(strip.len() as u64);
    }
    let counts = page.strips.iter().map(|s| s.len() as u64).collect();
    page.entries.push((tags::STRIP_OFFSETS, numbers(offsets)));
    page.entries
        .push((tags::STRIP_BYTE_COUNTS, numbers(counts)));
    page.entries.sort_by_key(|(tag, _)| *tag);

    let count = page.entries.len();
    let inline = if big { BIG_INLINE } else { CLASSIC_INLINE };
    let (table, value_start) = if big {
        (8 + count * 20 + 8, count as u64 * 20 + 16)
    } else {
        (2 + count * 12 + 4, count as u64 * 12 + 6)
    };
    let mut directory = Vec::with_capacity(table);
    let mut values = Vec::new();
    if big {
        directory.extend_from_slice(&(count as u64).to_le_bytes());
    } else {
        directory.extend_from_slice(&(count as u16).to_le_bytes());
    }
    for (tag, value) in &page.entries {
        let (kind, count, mut data) = value.to_le_bytes();
        directory.extend_from_slice(&tag.to_le_bytes());
        directory.extend_from_slice(&kind.to_le_bytes());
        directory.extend_from_slice(&number(count));
        if data.len() <= inline {
            data.resize(inline, 0);
            directory.extend_from_slice(&data);
        } else {
            let at = offset + value_start + values.len() as u64;
            directory.extend_from_slice(&number(at));
            values.extend_from_slice(&data);
            values.resize(even(values.len() as u64) as usize, 0);
        }
    }
    directory.extend_from_slice(&number(if last { 0 } else { end }));
    writer.write_all(&directory)?;
    writer.write_all(&values)?;
    for strip in page.strips.drain(..) {
        writer.write_all(&strip)?;
        if strip.len() % 2 == 1 {
            writer.write_all(&[0])?;
        }
    }
    Ok(end)
}

/// Compresses strips
struct StripEncoder {
    compression: Compression,
    predictor: Predictor,
    level: u8,
    samples: usize,
    sample_bytes: usize,
    row_bytes: usize,
}

impl StripEncoder {
    /// Compress all strips of an image
    fn encode_all(&self, data: &[u8], rows: usize, threads: u8) -> Vec<Vec<u8>> {
        let strips = data.chunks(rows * self.row_bytes);
        let mut encoded = vec![Vec::new(); strips.len()];

        #[cfg(feature = "std")]
        {
            let threads = usize::from(threads)
                .min(std::thread::available_parallelism().map_or(1, core::num::NonZero::get))
                .min(strips.len());
            if threads > 1 && self.compression != Compression::None {
                let jobs = std::sync::Mutex::new(strips.zip(&mut encoded));
                std::thread::scope(|scope| {
                    for _ in 0..threads {
                        scope.spawn(|| {
                            let mut lzw = None;
                            loop {
                                let job = jobs.lock().unwrap().next();
                                let Some((strip, out)) = job else {
                                    return;
                                };
                                self.encode(strip, out, &mut lzw);
                            }
                        });
                    }
                });
                return encoded;
            }
        }
        #[cfg(not(feature = "std"))]
        let _ = threads;

        let mut lzw = None;
        for (strip, out) in strips.zip(&mut encoded) {
            self.encode(strip, out, &mut lzw);
        }
        encoded
    }

    fn encode(&self, strip: &[u8], out: &mut Vec<u8>, lzw: &mut Option<lzw::LzwEncoder>) {
        let mut strip = strip.to_vec();
        let mut scratch = Vec::new();
        for row in strip.chunks_exact_mut(self.row_bytes) {
            self.prepare_row(row, &mut scratch);
        }
        match self.compression {
            Compression::PackBits => {
                for row in strip.chunks_exact(self.row_bytes) {
                    packbits::encode_row(row, out);
                }
            }
            Compression::Lzw => lzw
                .get_or_insert_with(lzw::LzwEncoder::new)
                .encode(&strip, out),
            Compression::Deflate => {
                let options = DeflateEncodingOptions::default().set_level(self.level);
                *out = DeflateEncoder::new_with_options(&strip, options).encode_zlib();
            }
            _ => *out = strip,
        }
    }

    /// Apply the predictor and bring samples in the byte order of the file
    fn prepare_row(&self, row: &mut [u8], scratch: &mut Vec<u8>) {
        let size = self.sample_bytes;
        match self.predictor {
            Predictor::Horizontal => {
                subtract_left(row, self.samples, size);
                to_little_endian(row, size);
            }
            Predictor::FloatingPoint => {
                scratch.clear();
                scratch.extend_from_slice(row);
                // the highest byte of every sample, then the next ones
                for (i, plane) in row.chunks_exact_mut(scratch.len() / size).enumerate() {
                    let at = if cfg!(target_endian = "little") { size - 1 - i } else { i };
                    for (o, sample) in plane.iter_mut().zip(scratch.chunks_exact(size)) {
                        *o = sample[at];
                    }
                }
                subtract_left(row, self.samples, 1);
            }
            _ => to_little_endian(row, size),
        }
    }
}

fn to_little_endian(row: &mut [u8], size: usize) {
    if cfg!(target_endian = "big") && size > 1 {
        row.chunks_exact_mut(size).for_each(<[u8]>::reverse);
    }
}

/// Replace every sample, of `size` bytes in native order, by its difference to
/// the one in the pixel on the left
fn subtract_left(row: &mut [u8], samples: usize, size: usize) {
    macro_rules! differences {
        ($t:ty, $size:literal) => {
            // from the right, so that the pixels on the left are unchanged
            for i in (samples * $size..row.len()).step_by($size).rev() {
                let left = i - samples * $size;
                let a = <$t>::from_ne_bytes(row[left..left + $size].try_into().unwrap());
                let b = <$t>::from_ne_bytes(row[i..i + $size].try_into().unwrap());
                row[i..i + $size].copy_from_slice(&b.wrapping_sub(a).to_ne_bytes());
            }
        };
    }
    match size {
        1 => differences!(u8, 1),
        2 => differences!(u16, 2),
        4 => differences!(u32, 4),
        _ => differences!(u64, 8),
    }
}
