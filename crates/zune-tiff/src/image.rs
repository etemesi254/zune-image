/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! What the tags of a page say about its image, checked and with the gaps
//! filled in.
//!
//! Many writers leave tags out or get them wrong. Whatever has one sensible
//! reading is accepted, in strict mode it is an error.

use alloc::vec;
use alloc::vec::Vec;
use core::num::NonZeroU32;

use zune_core::bit_depth::{BitDepth, ByteEndian};
use zune_core::bytestream::ZByteReaderTrait;
use zune_core::colorspace::ColorSpace;
use zune_core::log::warn;
use zune_core::options::DecoderOptions;

use crate::color::{Color, Direct, Lab, Palette, YCbCr};
use crate::compression::fax::FaxKind;
use crate::enums::{Alpha, Compression, Photometric, Predictor, SampleFormat};
use crate::errors::TiffDecoderErrors;
use crate::ifd::{Container, Directory};
use crate::tags;

/// Value of [`tags::PLANAR_CONFIGURATION`] for planar images
const PLANAR: u64 = 2;
/// Value of [`tags::FILL_ORDER`] for bytes that start with their lowest bit
const LOW_BIT_FIRST: u64 = 2;
/// Values of [`tags::EXTRA_SAMPLES`]
const PREMULTIPLIED_ALPHA: u64 = 1;
const STRAIGHT_ALPHA: u64 = 2;
/// Value of [`tags::INK_SET`] for inks other than CMYK
const OTHER_INKS: u64 = 2;

/// Information about a page, from
/// [`TiffDecoder::info`](crate::TiffDecoder::info)
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct TiffInfo {
    pub width: usize,
    pub height: usize,
    /// Samples stored for every pixel, alpha and others included
    pub samples_per_pixel: usize,
    /// The size of each of these samples, they can differ
    pub bits_per_sample: Vec<u8>,
    pub sample_format: SampleFormat,
    pub photometric: Photometric,
    pub compression: Compression,
    pub predictor: Predictor,
    /// Whether each sample has strips or tiles of its own, instead of pixels
    /// being stored whole
    pub planar: bool,
    pub alpha: Alpha,
    /// How to turn the image to display it, 1 to 8 as in EXIF. The decoder
    /// does not turn it
    pub orientation: u16,
    /// The value of [`NEW_SUBFILE_TYPE`](crate::tags::NEW_SUBFILE_TYPE)
    pub subfile_type: u32,
    pub chunks: ChunkLayout,
}

impl TiffInfo {
    /// Whether this page is a smaller version of another one
    pub const fn is_reduced(&self) -> bool {
        self.subfile_type & 1 != 0
    }
    /// Whether this page is a transparency mask for another one
    pub const fn is_mask(&self) -> bool {
        self.subfile_type & 4 != 0
    }
}

/// How an image is cut into strips or tiles, the parts that are compressed on
/// their own
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub struct ChunkLayout {
    /// Size of a chunk. Strips have the width of the image, and the last one
    /// can have fewer rows. Tiles at the right and bottom reach over the edge
    pub width: usize,
    pub height: usize,
    /// Number of chunks next to each other
    pub across: usize,
    /// Number of chunks below each other
    pub down: usize,
    /// Number of times the image is covered, once per sample for planar images
    pub planes: usize,
    pub tiled: bool,
}

impl ChunkLayout {
    /// Number of chunks in the image
    pub const fn count(&self) -> usize {
        self.across * self.down * self.planes
    }
}

/// Tags of the older kind of JPEG compression
#[derive(Clone, Debug, Default)]
#[cfg_attr(not(feature = "jpeg"), allow(dead_code))]
pub(crate) struct OldJpeg {
    /// Offset and length of a whole JPEG
    pub stream: Option<(u64, u64)>,
    /// Offsets of the tables, if there is no such stream
    pub quantization: Vec<u64>,
    pub dc: Vec<u64>,
    pub ac: Vec<u64>,
    pub restart_interval: u16,
    /// Pixels per chroma sample, horizontally and vertically
    pub subsampling: (u8, u8),
}

/// Everything needed to decode a page
#[derive(Clone)]
#[cfg_attr(not(feature = "jpeg"), allow(dead_code))]
pub(crate) struct Image {
    pub info: TiffInfo,
    /// Order of the bytes of samples
    pub endian: ByteEndian,
    /// The bits of each byte are in reverse
    pub low_bit_first: bool,
    /// The checksums of Deflate data are compared
    pub confirm_checksum: bool,
    /// Depth of the decoded image, `None` if it does not fit in one
    pub depth: Option<BitDepth>,
    pub colorspace: ColorSpace,
    pub color: Color,
    /// How many pixels share one chroma sample, horizontally and vertically.
    /// 1 if the chunks don't hold subsampled YCbCr
    pub subsampling: (usize, usize),
    pub fax: FaxKind,
    pub jpeg_tables: Vec<u8>,
    pub old_jpeg: Option<OldJpeg>,
    offsets: Vec<u64>,
    counts: Vec<u64>,
}

/// Reads tags of a page
struct Tags<'a, T: ZByteReaderTrait> {
    container: &'a mut Container<T>,
    directory: &'a Directory,
    strict: bool,
}

impl<T: ZByteReaderTrait> Tags<'_, T> {
    /// The integers of a tag. Outside strict mode a value that cannot be read
    /// is the same as none
    fn integers(&mut self, tag: u16) -> Result<Option<Vec<u64>>, TiffDecoderErrors> {
        let Some(entry) = self.directory.get(tag) else {
            return Ok(None);
        };
        let value = match self.container.read_value(&entry) {
            Ok(value) => value.and_then(|v| v.to_u64s()),
            Err(e) if self.strict => return Err(e),
            Err(_) => None,
        };
        match value {
            Some(v) if !v.is_empty() => Ok(Some(v)),
            _ if self.strict => Err(TiffDecoderErrors::InvalidTag(tag, "expected integers")),
            _ => {
                warn!("Tag {tag} has no usable value");
                Ok(None)
            }
        }
    }

    fn integer(&mut self, tag: u16) -> Result<Option<u64>, TiffDecoderErrors> {
        Ok(self.integers(tag)?.map(|v| v[0]))
    }

    /// The first value of a tag whose values are 16 bit numbers
    fn short(&mut self, tag: u16) -> Result<Option<u16>, TiffDecoderErrors> {
        Ok(self
            .integer(tag)?
            .map(|v| u16::try_from(v).unwrap_or(u16::MAX)))
    }

    /// `N` floats
    fn floats<const N: usize>(&mut self, tag: u16) -> Option<[f32; N]> {
        let entry = self.directory.get(tag)?;
        let values = self.container.read_value(&entry).ok()??.to_f64s()?;
        let mut out = [0.0; N];
        for (o, v) in out.iter_mut().zip(values.get(..N)?) {
            if !v.is_finite() {
                return None;
            }
            *o = *v as f32;
        }
        Some(out)
    }
}

impl Image {
    pub fn parse<T: ZByteReaderTrait>(
        container: &mut Container<T>, directory: &Directory, options: &DecoderOptions,
    ) -> Result<Image, TiffDecoderErrors> {
        let endian = container.endian;
        let strict = options.strict_mode();
        let mut tags = Tags {
            container: &mut *container,
            directory,
            strict,
        };

        let mut dimension = |tag, which, limit| {
            let value = tags
                .integer(tag)?
                .ok_or(TiffDecoderErrors::MissingTag(tag))?;
            let value = usize::try_from(value).unwrap_or(usize::MAX);
            if value == 0 {
                return Err(TiffDecoderErrors::ZeroDimensions);
            }
            if value > limit {
                return Err(TiffDecoderErrors::TooLargeDimensions(which, limit, value));
            }
            Ok(value)
        };
        let width = dimension(tags::IMAGE_WIDTH, "width", options.max_width())?;
        let height = dimension(tags::IMAGE_LENGTH, "height", options.max_height())?;

        let compression = match tags.short(tags::COMPRESSION)? {
            None | Some(0) => Compression::None,
            Some(v) => Compression::from_u16(v),
        };
        let is_fax = matches!(
            compression,
            Compression::CcittRle | Compression::CcittRleW | Compression::Fax3 | Compression::Fax4
        );

        // samples
        let bits = tags.integers(tags::BITS_PER_SAMPLE)?;
        let samples = match tags.short(tags::SAMPLES_PER_PIXEL)? {
            Some(0) => {
                return Err(TiffDecoderErrors::InvalidTag(
                    tags::SAMPLES_PER_PIXEL,
                    "a pixel has no samples",
                ))
            }
            Some(v) => usize::from(v),
            None => bits.as_ref().map_or(1, Vec::len).min(usize::from(u16::MAX)),
        };
        let bits = bits.unwrap_or_else(|| vec![1]);
        if strict && bits.len() < samples {
            return Err(TiffDecoderErrors::InvalidTag(
                tags::BITS_PER_SAMPLE,
                "fewer values than samples",
            ));
        }
        let last = bits[bits.len() - 1];
        let bits_per_sample = bits
            .into_iter()
            .chain(core::iter::repeat(last))
            .take(samples)
            .map(|b| match b {
                1..=64 => Ok(b as u8),
                _ => Err(TiffDecoderErrors::InvalidTag(
                    tags::BITS_PER_SAMPLE,
                    "expected 1 to 64 bits",
                )),
            })
            .collect::<Result<Vec<u8>, _>>()?;
        let max_bits = bits_per_sample.iter().copied().max().unwrap_or(1);

        let formats = tags
            .integers(tags::SAMPLE_FORMAT)?
            .unwrap_or_else(|| vec![1]);
        if formats.iter().any(|&f| f != formats[0]) {
            return Err(TiffDecoderErrors::InvalidTag(
                tags::SAMPLE_FORMAT,
                "samples of different types are not supported",
            ));
        }
        let sample_format = match SampleFormat::from_u16(formats[0] as u16) {
            SampleFormat::Undefined => SampleFormat::Uint,
            SampleFormat::Unknown(v) => {
                if strict {
                    return Err(TiffDecoderErrors::InvalidTag(
                        tags::SAMPLE_FORMAT,
                        "unknown type",
                    ));
                }
                warn!("Unknown sample format {v}");
                SampleFormat::Uint
            }
            v => v,
        };

        // color
        let mut photometric = match tags.short(tags::PHOTOMETRIC_INTERPRETATION)? {
            Some(v) => Photometric::from_u16(v),
            None if strict => {
                return Err(TiffDecoderErrors::MissingTag(
                    tags::PHOTOMETRIC_INTERPRETATION,
                ))
            }
            None if is_fax => Photometric::WhiteIsZero,
            None if samples >= 3 => Photometric::Rgb,
            None => Photometric::BlackIsZero,
        };
        let mut color_samples = match photometric {
            Photometric::Rgb
            | Photometric::YCbCr
            | Photometric::CieLab
            | Photometric::IccLab
            | Photometric::ItuLab
            | Photometric::LogLuv => 3,
            Photometric::Separated => 4,
            _ => 1,
        };
        if samples < color_samples && photometric != Photometric::Separated {
            if strict {
                return Err(TiffDecoderErrors::InvalidTag(
                    tags::SAMPLES_PER_PIXEL,
                    "too few samples for the colors",
                ));
            }
            warn!("{samples} samples are too few for {photometric:?}, treating as grayscale");
            photometric = Photometric::BlackIsZero;
            color_samples = 1;
        }

        let planar = samples > 1 && tags.integer(tags::PLANAR_CONFIGURATION)? == Some(PLANAR);
        let predictor = match compression {
            Compression::Lzw | Compression::Deflate | Compression::OldDeflate => tags
                .short(tags::PREDICTOR)?
                .map_or(Predictor::None, Predictor::from_u16),
            _ => Predictor::None,
        };

        let chunks = chunk_layout(&mut tags, width, height, samples, planar, options)?;

        // alpha
        let extra = tags.integers(tags::EXTRA_SAMPLES)?;
        let is_alpha = |v: &u64| matches!(*v, PREMULTIPLIED_ALPHA | STRAIGHT_ALPHA);
        let (alpha, alpha_at) = match &extra {
            Some(extra) => match extra.iter().position(is_alpha) {
                Some(i) if color_samples + i < samples => {
                    let alpha = if extra[i] == PREMULTIPLIED_ALPHA {
                        Alpha::Premultiplied
                    } else {
                        Alpha::Straight
                    };
                    (alpha, Some(color_samples + i))
                }
                _ => (Alpha::None, None),
            },
            // writers that leave the tag out mean alpha
            None if samples == color_samples + 1
                && matches!(
                    photometric,
                    Photometric::Rgb | Photometric::BlackIsZero | Photometric::WhiteIsZero
                ) =>
            {
                (Alpha::Straight, Some(color_samples))
            }
            None => (Alpha::None, None),
        };

        let info = TiffInfo {
            width,
            height,
            samples_per_pixel: samples,
            bits_per_sample,
            sample_format,
            photometric,
            compression,
            predictor,
            planar,
            alpha,
            orientation: tags
                .short(tags::ORIENTATION)?
                .filter(|v| (1..=8).contains(v))
                .unwrap_or(1),
            subfile_type: subfile_type(&mut tags)?,
            chunks,
        };

        let (color, colorspace, depth) =
            color(&mut tags, &info, max_bits, color_samples, alpha_at)?;

        let is_jpeg = matches!(compression, Compression::Jpeg | Compression::OldJpeg);
        // the samples of a JPEG with all components come out complete
        let subsampling = if photometric == Photometric::YCbCr && !(is_jpeg && !planar) {
            let (h, v) = subsampling(&mut tags)?;
            (usize::from(h), usize::from(v))
        } else {
            (1, 1)
        };

        let fax = match compression {
            Compression::CcittRle => FaxKind::Aligned(8),
            Compression::CcittRleW => FaxKind::Aligned(16),
            Compression::Fax3 => FaxKind::Group3 {
                two_dimensional: tags.integer(tags::T4_OPTIONS)?.unwrap_or(0) & 1 == 1,
            },
            _ => FaxKind::Group4,
        };
        let jpeg_tables = match directory.get(tags::JPEG_TABLES) {
            Some(entry) if compression == Compression::Jpeg => tags
                .container
                .read_value(&entry)?
                .and_then(|v| v.into_bytes())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        let old_jpeg = if compression == Compression::OldJpeg {
            Some(old_jpeg(&mut tags, photometric == Photometric::YCbCr)?)
        } else {
            None
        };

        let mut image = Image {
            info,
            endian,
            low_bit_first: !is_jpeg && tags.integer(tags::FILL_ORDER)? == Some(LOW_BIT_FIRST),
            confirm_checksum: options.inflate_get_confirm_adler(),
            depth,
            colorspace,
            color,
            subsampling,
            fax,
            jpeg_tables,
            old_jpeg,
            offsets: Vec::new(),
            counts: Vec::new(),
        };
        // sizes that overflow are found here once, and not checked again
        image
            .chunk_bytes(0, chunks.height)
            .filter(|&size| size <= isize::MAX as usize)
            .ok_or(TiffDecoderErrors::OverflowError("strip or tile size"))?;
        image.find_chunks(&mut tags)?;
        #[cfg(feature = "jpeg")]
        image.prepare_old_jpeg(container)?;
        Ok(image)
    }

    /// Bring an image with the old kind of JPEG compression into the form of
    /// the new one
    #[cfg(feature = "jpeg")]
    fn prepare_old_jpeg<T: ZByteReaderTrait>(
        &mut self, container: &mut Container<T>,
    ) -> Result<(), TiffDecoderErrors> {
        let Some(old) = &self.old_jpeg else {
            return Ok(());
        };
        if let Some((offset, length)) = old.stream {
            let mut start = Vec::new();
            container.read_at(offset, 2, &mut start)?;
            if start == [0xFF, 0xD8] {
                // All of the image is one JPEG. Its length can be wrong or
                // missing, the decoder finds the end by itself
                let raw = (self.info.width as u64) * (self.info.height as u64);
                self.offsets = vec![offset];
                self.counts = vec![length.max(raw * 3 + 4096)];
                self.info.chunks = ChunkLayout {
                    width: self.info.width,
                    height: self.info.height,
                    across: 1,
                    down: 1,
                    planes: 1,
                    tiled: false,
                };
                return Ok(());
            }
        }
        if !old.quantization.is_empty() {
            self.jpeg_tables = crate::compression::jpeg::old_tables(container, old)?;
        }
        Ok(())
    }

    /// Read where the strips or tiles are
    fn find_chunks<T: ZByteReaderTrait>(
        &mut self, tags: &mut Tags<T>,
    ) -> Result<(), TiffDecoderErrors> {
        let chunks = self.info.chunks;
        let expected = chunks.count();
        let strips = (tags::STRIP_OFFSETS, tags::STRIP_BYTE_COUNTS);
        let tiles = (tags::TILE_OFFSETS, tags::TILE_BYTE_COUNTS);
        // some writers use the tags for strips for tiles
        let (first, second) = if chunks.tiled { (tiles, strips) } else { (strips, tiles) };
        let mut offsets = tags.integers(first.0)?;
        if offsets.is_none() {
            offsets = tags.integers(second.0)?;
        }
        self.offsets = match offsets {
            Some(v) => v,
            // everything can be in the one JPEG stream
            None if self.old_jpeg.is_some() => Vec::new(),
            None => return Err(TiffDecoderErrors::MissingTag(first.0)),
        };
        if tags.strict && self.offsets.len() < expected {
            return Err(TiffDecoderErrors::InvalidTag(
                first.0,
                "fewer strips or tiles than the image needs",
            ));
        }
        self.offsets.truncate(expected);

        let mut counts = tags.integers(first.1)?;
        if counts.is_none() {
            counts = tags.integers(second.1)?;
        }
        let mut counts = counts.unwrap_or_default();
        counts.resize(self.offsets.len(), 0);

        // Sizes can be missing or 0. The data then goes on to the next strip at
        // most, and is not much longer than without compression
        for i in 0..counts.len() {
            let offset = self.offsets[i];
            let raw = self.encoded_chunk_bytes(i) as u64;
            let uncompressed = self.info.compression == Compression::None;
            // a sparse file has no data for this chunk
            if offset == 0 {
                counts[i] = 0;
            } else if counts[i] == 0 {
                let next = self.offsets.get(i + 1).copied().unwrap_or(0);
                counts[i] = if uncompressed {
                    raw
                } else {
                    let limit = raw.saturating_mul(2).saturating_add(4096);
                    match next.checked_sub(offset) {
                        Some(gap @ 1..) => gap.min(limit),
                        _ => limit,
                    }
                };
            } else if uncompressed && counts.len() == 1 && counts[i] < raw {
                // wrong sizes for a single strip are common enough that
                // libtiff ignores them too
                counts[i] = raw;
            }
        }
        self.counts = counts;
        Ok(())
    }

    /// Where a chunk is in the file, as offset and length. `None` if the file
    /// has no data for it
    pub fn chunk_location(&self, index: usize) -> Option<(u64, u64)> {
        match (self.offsets.get(index), self.counts.get(index)) {
            (Some(&offset), Some(&count)) if count > 0 => Some((offset, count)),
            _ => None,
        }
    }

    /// The bits of all samples, if they are the same for all
    pub fn uniform_bits(&self) -> Option<u8> {
        let bits = &self.info.bits_per_sample;
        bits.iter().all(|&b| b == bits[0]).then_some(bits[0])
    }

    pub fn is_subsampled(&self) -> bool {
        self.subsampling != (1, 1)
    }

    /// Bytes of one row of a chunk of `plane`, for chunks that are not
    /// subsampled
    pub fn row_bytes(&self, plane: usize) -> usize {
        self.checked_row_bytes(plane).unwrap_or(usize::MAX)
    }

    fn checked_row_bytes(&self, plane: usize) -> Option<usize> {
        let bits = &self.info.bits_per_sample;
        let bits = if self.info.planar {
            usize::from(bits[plane])
        } else {
            bits.iter().map(|&b| usize::from(b)).sum()
        };
        Some(self.info.chunks.width.checked_mul(bits)?.div_ceil(8))
    }

    /// Decompressed size of `rows` rows of a chunk of `plane`
    pub fn chunk_bytes(&self, plane: usize, rows: usize) -> Option<usize> {
        if !self.is_subsampled() {
            return self.checked_row_bytes(plane)?.checked_mul(rows);
        }
        let (h, v) = self.subsampling;
        let units = self
            .info
            .chunks
            .width
            .div_ceil(h)
            .checked_mul(rows.div_ceil(v))?;
        match (self.info.planar, plane) {
            // all luma samples that share a chroma sample, then Cb and Cr
            (false, _) => units.checked_mul(h * v + 2),
            (true, 0) => self.info.chunks.width.checked_mul(rows),
            (true, _) => Some(units),
        }
    }

    /// Number of rows stored in the chunks at `down`
    pub fn chunk_rows(&self, down: usize) -> usize {
        let chunks = &self.info.chunks;
        if chunks.tiled {
            chunks.height
        } else {
            chunks.height.min(self.info.height - down * chunks.height)
        }
    }

    fn encoded_chunk_bytes(&self, index: usize) -> usize {
        let chunks = &self.info.chunks;
        let per_plane = chunks.across * chunks.down;
        let rows = self.chunk_rows(index % per_plane / chunks.across);
        self.chunk_bytes(index / per_plane, rows).unwrap_or(0)
    }
}

fn chunk_layout<T: ZByteReaderTrait>(
    tags: &mut Tags<T>, width: usize, height: usize, samples: usize, planar: bool,
    options: &DecoderOptions,
) -> Result<ChunkLayout, TiffDecoderErrors> {
    let mut tile_side = |tag, which, limit: usize, side: usize| {
        let value = tags.integer(tag)?.filter(|&v| v != 0);
        let Some(value) = value else {
            return Ok(None);
        };
        // tiles can be larger than the image, within reason
        let limit = limit.max(side).saturating_add(4096);
        match usize::try_from(value) {
            Ok(value) if value <= limit => Ok(Some(value)),
            _ => Err(TiffDecoderErrors::TooLargeDimensions(
                which,
                limit,
                usize::try_from(value).unwrap_or(usize::MAX),
            )),
        }
    };
    let tile_width = tile_side(tags::TILE_WIDTH, "tile width", options.max_width(), width)?;
    let tile_height = tile_side(
        tags::TILE_LENGTH,
        "tile height",
        options.max_height(),
        height,
    )?;
    let tiled = tile_width.is_some() || tile_height.is_some();
    let (chunk_width, chunk_height) = if tiled {
        (tile_width.unwrap_or(width), tile_height.unwrap_or(height))
    } else {
        let rows = tags.integer(tags::ROWS_PER_STRIP)?.filter(|&v| v != 0);
        let rows = rows.and_then(|v| usize::try_from(v).ok());
        (width, rows.map_or(height, |v| v.min(height)))
    };
    let layout = ChunkLayout {
        width: chunk_width,
        height: chunk_height,
        across: width.div_ceil(chunk_width),
        down: height.div_ceil(chunk_height),
        planes: if planar { samples } else { 1 },
        tiled,
    };
    layout
        .across
        .checked_mul(layout.down)
        .and_then(|v| v.checked_mul(layout.planes))
        .ok_or(TiffDecoderErrors::OverflowError("number of chunks"))?;
    Ok(layout)
}

fn subfile_type<T: ZByteReaderTrait>(tags: &mut Tags<T>) -> Result<u32, TiffDecoderErrors> {
    if let Some(v) = tags.integer(tags::NEW_SUBFILE_TYPE)? {
        return Ok(v as u32);
    }
    Ok(match tags.integer(tags::SUBFILE_TYPE)? {
        Some(2) => 1,
        Some(3) => 2,
        _ => 0,
    })
}

/// How many pixels share a chroma sample, horizontally and vertically
fn subsampling<T: ZByteReaderTrait>(tags: &mut Tags<T>) -> Result<(u8, u8), TiffDecoderErrors> {
    let v = tags.integers(tags::YCBCR_SUB_SAMPLING)?;
    match v.as_deref() {
        None => Ok((2, 2)),
        Some([h @ (1 | 2 | 4), v @ (1 | 2 | 4), ..]) => Ok((*h as u8, *v as u8)),
        Some(_) => Err(TiffDecoderErrors::InvalidTag(
            tags::YCBCR_SUB_SAMPLING,
            "expected 1, 2 or 4",
        )),
    }
}

fn old_jpeg<T: ZByteReaderTrait>(
    tags: &mut Tags<T>, is_ycbcr: bool,
) -> Result<OldJpeg, TiffDecoderErrors> {
    let stream = tags.integer(tags::JPEG_INTERCHANGE_FORMAT)?.map(|offset| {
        let length = tags
            .integer(tags::JPEG_INTERCHANGE_FORMAT_LENGTH)
            .ok()
            .flatten();
        (offset, length.unwrap_or(0))
    });
    Ok(OldJpeg {
        stream: stream.filter(|&(offset, _)| offset != 0),
        quantization: tags.integers(tags::JPEG_Q_TABLES)?.unwrap_or_default(),
        dc: tags.integers(tags::JPEG_DC_TABLES)?.unwrap_or_default(),
        ac: tags.integers(tags::JPEG_AC_TABLES)?.unwrap_or_default(),
        subsampling: if is_ycbcr { subsampling(tags)? } else { (1, 1) },
        restart_interval: tags.short(tags::JPEG_RESTART_INTERVAL)?.unwrap_or(0),
    })
}

/// The depth that holds samples of `bits` bits, `None` if none does
fn depth_for(bits: u8, format: SampleFormat) -> Option<BitDepth> {
    match (format, bits) {
        (SampleFormat::Uint, 1..=8) => Some(BitDepth::Eight),
        (SampleFormat::Uint, 9..=16) => Some(BitDepth::Sixteen),
        (SampleFormat::Uint, 17..=32) | (SampleFormat::Float, 16 | 24 | 32 | 64) => {
            Some(BitDepth::Float32)
        }
        _ => None,
    }
}

/// How pixels become an image: the conversion, its colorspace and its depth
fn color<T: ZByteReaderTrait>(
    tags: &mut Tags<T>, info: &TiffInfo, max_bits: u8, color_samples: usize, alpha: Option<usize>,
) -> Result<(Color, ColorSpace, Option<BitDepth>), TiffDecoderErrors> {
    let samples = info.samples_per_pixel;
    let is_float = info.sample_format == SampleFormat::Float;
    let same_bits = info.bits_per_sample.iter().all(|&b| b == max_bits);
    // there are no floats of different sizes in one pixel
    let depth = depth_for(max_bits, info.sample_format).filter(|_| same_bits || !is_float);
    let is_uint = info.sample_format == SampleFormat::Uint;
    // conversions that work on 8 or 16 bit samples
    let converted_depth = match (is_uint, max_bits) {
        (true, 8) => Some(BitDepth::Eight),
        (true, 16) => Some(BitDepth::Sixteen),
        _ => None,
    };
    let with_alpha = |without, with| if alpha.is_some() { with } else { without };
    let bits = &info.bits_per_sample;
    let direct = |count: usize, invert| {
        Color::Direct(Direct::new((0..count).chain(alpha).collect(), invert, bits))
    };
    // samples without a meaning we know
    let bands = |samples: usize| {
        let colorspace = match samples {
            1 => ColorSpace::Luma,
            n => ColorSpace::MultiBand(NonZeroU32::new(n as u32).unwrap()),
        };
        let color = Color::Direct(Direct::new((0..samples).collect(), false, bits));
        (color, colorspace)
    };

    let (color, colorspace) = match info.photometric {
        Photometric::WhiteIsZero | Photometric::BlackIsZero | Photometric::TransparencyMask => {
            if alpha.is_none() && samples > 1 {
                bands(samples)
            } else {
                (
                    direct(1, info.photometric == Photometric::WhiteIsZero),
                    with_alpha(ColorSpace::Luma, ColorSpace::LumaA),
                )
            }
        }
        Photometric::Rgb => (
            direct(3, false),
            with_alpha(ColorSpace::RGB, ColorSpace::RGBA),
        ),
        Photometric::Palette => {
            let map = tags
                .integers(tags::COLOR_MAP)?
                .ok_or(TiffDecoderErrors::MissingTag(tags::COLOR_MAP))?;
            if !is_uint || info.bits_per_sample[0] > 16 {
                return Err(TiffDecoderErrors::InvalidTag(
                    tags::BITS_PER_SAMPLE,
                    "palette images have up to 16 bits",
                ));
            }
            let palette = Palette::new(&map, info.bits_per_sample[0], alpha);
            let depth = Some(palette.depth());
            return Ok((
                Color::Palette(palette),
                with_alpha(ColorSpace::RGB, ColorSpace::RGBA),
                depth,
            ));
        }
        Photometric::Separated => {
            let other_inks = tags.integer(tags::INK_SET)? == Some(OTHER_INKS);
            if samples < color_samples || other_inks {
                bands(samples)
            } else {
                // there is no colorspace with alpha for these
                let color = Color::Direct(Direct::new((0..4).collect(), false, bits));
                (color, ColorSpace::CMYK)
            }
        }
        Photometric::YCbCr => {
            let ycbcr = YCbCr::new(
                tags.floats(tags::YCBCR_COEFFICIENTS),
                tags.floats(tags::REFERENCE_BLACK_WHITE),
                alpha,
            );
            let is_jpeg = matches!(info.compression, Compression::Jpeg | Compression::OldJpeg);
            let color = if is_jpeg && !info.planar && samples == 3 && ycbcr.is_usual() {
                // the JPEG decoder converts these, faster
                direct(3, false)
            } else {
                Color::YCbCr(ycbcr)
            };
            return Ok((
                color,
                with_alpha(ColorSpace::RGB, ColorSpace::RGBA),
                converted_depth,
            ));
        }
        Photometric::CieLab | Photometric::IccLab | Photometric::ItuLab => {
            return Ok((
                Color::Lab(Lab::new(info.photometric, alpha)),
                with_alpha(ColorSpace::RGB, ColorSpace::RGBA),
                converted_depth,
            ));
        }
        _ if samples == 3 => (direct(3, false), ColorSpace::RGB),
        _ => bands(samples),
    };
    Ok((color, colorspace, depth))
}
