/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
use alloc::vec;
use alloc::vec::Vec;
use core::ops::Range;

use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::ZByteReaderTrait;
use zune_core::colorspace::ColorSpace;
use zune_core::log::{trace, warn};
use zune_core::options::DecoderOptions;
use zune_core::result::DecodingResult;

use crate::compression::{Decompressor, StripReader};
use crate::enums::Alpha;
use crate::errors::TiffDecoderErrors;
use crate::ifd::{Container, Directory, TagValue};
use crate::image::{Image, TiffInfo};
use crate::pixels::{Output, Plan, Progress, Region, Scratch, Target};
use crate::samples::TiffSamples;
use crate::tags;

/// Results smaller than this are decoded on one thread, starting more takes
/// longer than it saves
#[cfg(feature = "std")]
const MIN_THREADED_BYTES: usize = 1 << 18;

/// A TIFF decoder.
///
/// A file has one or more pages, each an image with a size and type of its
/// own. The decoder starts with the first one, [`select_page`] goes to others.
///
/// [`decode`] gives an image: grayscale, RGB, CMYK or bands, with or without
/// alpha, as 8 bit, 16 bit or float samples that use the full range.
/// [`decode_samples`] gives the numbers the file has, for data that is not
/// meant to be looked at. Both can decode a part of the image, reading only
/// the strips or tiles that are needed.
///
/// # Example
/// ```no_run
/// use zune_core::bytestream::ZCursor;
/// use zune_tiff::TiffDecoder;
///
/// let data = std::fs::read("scan.tiff").unwrap();
/// let mut decoder = TiffDecoder::new(ZCursor::new(&data));
/// decoder.decode_headers().unwrap();
///
/// for page in 0..decoder.num_pages() {
///     decoder.select_page(page).unwrap();
///     let pixels = decoder.decode().unwrap();
///     println!("{:?} {:?}", decoder.dimensions(), decoder.colorspace());
/// }
/// ```
///
/// [`select_page`]: Self::select_page
/// [`decode`]: Self::decode
/// [`decode_samples`]: Self::decode_samples
pub struct TiffDecoder<T: ZByteReaderTrait> {
    container: Container<T>,
    options: DecoderOptions,
    read_headers: bool,
    /// Offsets of the directories of all pages
    pages: Vec<u64>,
    /// Tags of the selected page
    directory: Directory,
    image: Option<Image>,
    row_buffers: RowBuffers,
}

impl<T: ZByteReaderTrait> TiffDecoder<T> {
    /// Create a decoder with default options
    pub fn new(source: T) -> TiffDecoder<T> {
        TiffDecoder::new_with_options(source, DecoderOptions::default())
    }

    /// Create a decoder with the given options.
    ///
    /// The options set limits on the width and height, the number of threads,
    /// and strict mode: in strict mode damaged strips and questionable tags
    /// are errors, otherwise what could be decoded is kept.
    pub fn new_with_options(source: T, options: DecoderOptions) -> TiffDecoder<T> {
        TiffDecoder {
            container: Container::new(source),
            options,
            read_headers: false,
            pages: Vec::new(),
            directory: Directory::default(),
            image: None,
            row_buffers: RowBuffers::default(),
        }
    }

    /// The options the decoder uses
    pub const fn options(&self) -> &DecoderOptions {
        &self.options
    }

    /// Change the options the decoder uses. Limits and strictness apply to
    /// pages selected after this
    pub fn set_options(&mut self, options: DecoderOptions) {
        self.options = options;
    }

    /// The reader this decoder was made with
    pub fn into_inner(self) -> T {
        self.container.into_inner()
    }

    /// Read the file header, find all pages and select the first one.
    ///
    /// Does nothing if that was done already.
    pub fn decode_headers(&mut self) -> Result<(), TiffDecoderErrors> {
        if self.read_headers {
            return Ok(());
        }
        let first = self.container.read_header()?;
        self.find_pages(first)?;
        trace!("Pages: {}", self.pages.len());
        self.read_headers = true;
        if let Err(e) = self.select_directory(self.pages[0]) {
            // say so again when called again
            self.read_headers = false;
            return Err(e);
        }
        Ok(())
    }

    fn find_pages(&mut self, first: u64) -> Result<(), TiffDecoderErrors> {
        self.pages.clear();
        let mut seen = alloc::collections::BTreeSet::new();
        let mut offset = first;
        // a directory that was seen before would start a loop
        while offset != 0 && seen.insert(offset) {
            self.pages.push(offset);
            offset = match self.container.next_directory(offset) {
                Ok(next) => next,
                Err(e) if self.options.strict_mode() => return Err(e),
                Err(_) => {
                    warn!("The list of pages is cut short");
                    0
                }
            };
        }
        if self.pages.is_empty() {
            return Err(TiffDecoderErrors::Static("The file has no pages"));
        }
        Ok(())
    }

    /// Number of pages, 0 before the headers are read
    pub fn num_pages(&self) -> usize {
        self.pages.len()
    }

    /// Select a page, the first is 0. Everything the decoder says and decodes
    /// is about the selected page.
    ///
    /// If it returns an error for a page that exists, no page is selected but
    /// [`tag`](Self::tag) still reads its tags.
    pub fn select_page(&mut self, page: usize) -> Result<(), TiffDecoderErrors> {
        if !self.read_headers {
            let first = self.container.read_header()?;
            self.find_pages(first)?;
            self.read_headers = true;
        }
        let offset = *self
            .pages
            .get(page)
            .ok_or(TiffDecoderErrors::NoSuchPage(page, self.pages.len()))?;
        self.select_directory(offset)
    }

    /// Select the image described by the directory at `offset`, such as one of
    /// the [`sub_directories`](Self::sub_directories) of a page
    pub fn select_directory(&mut self, offset: u64) -> Result<(), TiffDecoderErrors> {
        self.image = None;
        self.directory = self.container.read_directory(offset)?;
        let image = Image::parse(&mut self.container, &self.directory, &self.options)?;
        trace!("Image: {:?}", image.info);
        trace!("Depth: {:?}", image.depth);
        trace!("Colorspace: {:?}", image.colorspace);
        self.image = Some(image);
        Ok(())
    }

    /// Offsets of the images stored below the selected page: smaller versions
    /// in pyramids, or the full image in camera files
    pub fn sub_directories(&mut self) -> Result<Vec<u64>, TiffDecoderErrors> {
        Ok(self
            .tag(tags::SUB_IFDS)?
            .and_then(|v| v.to_u64s())
            .unwrap_or_default())
    }

    /// Information about the selected page
    pub fn info(&self) -> Option<&TiffInfo> {
        self.image.as_ref().map(|image| &image.info)
    }

    /// Width and height of the selected page
    pub fn dimensions(&self) -> Option<(usize, usize)> {
        self.info().map(|info| (info.width, info.height))
    }

    /// Colorspace of the decoded page
    pub fn colorspace(&self) -> Option<ColorSpace> {
        self.image.as_ref().map(|image| image.colorspace)
    }

    /// Depth of the decoded page. `None` before the headers are read, and for
    /// samples that only [`decode_samples`](Self::decode_samples) supports
    pub fn depth(&self) -> Option<BitDepth> {
        self.image.as_ref().and_then(|image| image.depth)
    }

    /// Whether the colors of the decoded page are multiplied by its alpha
    pub fn is_premultiplied(&self) -> bool {
        self.info()
            .is_some_and(|info| info.alpha == Alpha::Premultiplied)
    }

    /// Size of the buffer [`decode_into`](Self::decode_into) needs, in bytes.
    /// `None` if [`depth`](Self::depth) is
    pub fn output_buffer_size(&self) -> Option<usize> {
        let (width, height) = self.dimensions()?;
        width
            .checked_mul(height)?
            .checked_mul(self.colorspace()?.num_components())?
            .checked_mul(self.depth()?.size_of())
    }

    /// The value of a tag of the selected page, [`tags`](crate::tags) has
    /// names for many. `None` if the page does not have it
    pub fn tag(&mut self, tag: u16) -> Result<Option<TagValue>, TiffDecoderErrors> {
        match self.directory.get(tag) {
            Some(entry) => self.container.read_value(&entry),
            None => Ok(None),
        }
    }

    /// The numbers of all tags the selected page has
    pub fn tag_numbers(&self) -> impl Iterator<Item = u16> + '_ {
        self.directory.entries.iter().map(|entry| entry.tag)
    }

    /// Read all tags of the directory at `offset`, without selecting it. For
    /// directories that are not images, as
    /// [`EXIF_IFD`](crate::tags::EXIF_IFD) and
    /// [`GPS_IFD`](crate::tags::GPS_IFD) point to. Values that cannot be read
    /// are left out.
    pub fn read_directory(
        &mut self, offset: u64,
    ) -> Result<Vec<(u16, TagValue)>, TiffDecoderErrors> {
        let directory = self.container.read_directory(offset)?;
        let mut values = Vec::with_capacity(directory.entries.len());
        for entry in &directory.entries {
            if let Ok(Some(value)) = self.container.read_value(entry) {
                values.push((entry.tag, value));
            }
        }
        Ok(values)
    }

    /// The ICC color profile of the selected page
    pub fn icc_profile(&mut self) -> Result<Option<Vec<u8>>, TiffDecoderErrors> {
        Ok(self
            .tag(tags::ICC_PROFILE)?
            .and_then(TagValue::into_bytes)
            .filter(|icc| !icc.is_empty()))
    }

    /// The compressed data of one strip or tile, as it is in the file.
    ///
    /// They are counted from left to right, then from top to bottom, then by
    /// plane, [`TiffInfo::chunks`] says how many there are. Empty if the file
    /// has no data for it. This works for any compression.
    pub fn read_raw_chunk(&mut self, index: usize) -> Result<Vec<u8>, TiffDecoderErrors> {
        let image = self.image.as_ref().ok_or(NOT_READ)?;
        if index >= image.info.chunks.count() {
            return Err(TiffDecoderErrors::InvalidRegion);
        }
        let mut data = Vec::new();
        if let Some((offset, length)) = image.chunk_location(index) {
            self.container.read_at(offset, length, &mut data)?;
        }
        Ok(data)
    }

    /// Decode the selected page.
    ///
    /// Samples use the full range of their type, and 0.0 to 1.0 for floats:
    /// those of 1 to 8 bits become [`U8`](DecodingResult::U8), those of 9 to 16
    /// bits [`U16`](DecodingResult::U16) and those of 17 to 32 bits
    /// [`F32`](DecodingResult::F32). Floats keep their value, also outside of
    /// that range. Palettes, YCbCr and L*a*b* are converted to RGB.
    ///
    /// The samples of a pixel are next to each other, with the components of
    /// [`colorspace`](Self::colorspace).
    ///
    /// # Errors
    /// If the compression or the samples are not supported, or nothing could be
    /// decoded. Signed samples and 64 bit integers have no place here, see
    /// [`decode_samples`](Self::decode_samples).
    pub fn decode(&mut self) -> Result<DecodingResult, TiffDecoderErrors> {
        self.decode_headers()?;
        let region = self.whole_page()?;
        self.decode_region(region)
    }

    /// [`decode`](Self::decode) a part of the selected page
    pub fn decode_region(&mut self, region: Region) -> Result<DecodingResult, TiffDecoderErrors> {
        self.decode_headers()?;
        let image = self.image.as_ref().ok_or(NOT_READ)?;
        let depth = supported_depth(image)?;
        let output = Output::Image(depth);
        let size = Plan::new(image, region, output, false)?
            .output_bytes()
            .ok_or(TiffDecoderErrors::OverflowError("image size"))?;
        Ok(match depth {
            BitDepth::Eight => {
                let mut out = vec![0_u8; size];
                self.run(region, output, &mut out)?;
                DecodingResult::U8(out)
            }
            BitDepth::Sixteen => {
                let mut out = vec![0_u16; size / 2];
                self.run(region, output, bytemuck::cast_slice_mut(&mut out))?;
                DecodingResult::U16(out)
            }
            _ => {
                let mut out = vec![0_f32; size / 4];
                self.run(region, output, bytemuck::cast_slice_mut(&mut out))?;
                DecodingResult::F32(out)
            }
        })
    }

    /// Begin reading [`decode_region`](Self::decode_region) a few rows at a
    /// time, from the top to the bottom, with
    /// [`read_scanlines`](ScanlineDecodeSession::read_scanlines).
    ///
    /// Strips of whole pixels without compression, with Deflate or with LZW are
    /// read and decompressed along with the rows, so an image that is one large
    /// strip takes no more memory than one of many small strips. Others are
    /// decompressed whole. All of it is done on one thread, in buffers that the
    /// decoder keeps for the next session.
    ///
    /// # Example
    /// ```no_run
    /// use zune_core::bytestream::ZCursor;
    /// use zune_tiff::{Region, TiffDecoder};
    ///
    /// let data = std::fs::read("scan.tiff").unwrap();
    /// let mut decoder = TiffDecoder::new(ZCursor::new(&data));
    /// decoder.decode_headers().unwrap();
    /// let (width, height) = decoder.dimensions().unwrap();
    /// let page = Region { x: 0, y: 0, width, height };
    /// let mut session = decoder.scanline_output(page).unwrap();
    /// // any number of rows will do, as long as there is room for one
    /// const ROWS_AT_A_TIME: usize = 16;
    /// let mut rows = vec![0; ROWS_AT_A_TIME * session.output_row_bytes()];
    /// loop {
    ///     let read = session.read_scanlines(&mut rows).unwrap();
    ///     if read == 0 {
    ///         break;
    ///     }
    ///     println!("{read} rows, up to {}", session.output_scanline());
    /// }
    /// ```
    ///
    /// # Errors
    /// Those of [`decode`](Self::decode) that are known before any row is.
    pub fn scanline_output(
        &mut self, region: Region
    ) -> Result<ScanlineDecodeSession<'_, T>, TiffDecoderErrors> {
        self.decode_headers()?;
        let image = self.image.as_ref().ok_or(NOT_READ)?;
        let depth = supported_depth(image)?;
        let output = Output::Image(depth);
        let plan = Plan::new(image, region, output, self.options.strict_mode())?;
        let bytes = plan
            .output_bytes()
            .ok_or(TiffDecoderErrors::OverflowError("image size"))?;
        Ok(ScanlineDecodeSession {
            container: &mut self.container,
            image,
            row_bytes: bytes.checked_div(region.height).unwrap_or(0),
            height: region.height,
            scanline: 0,
            bands: plan.bands(),
            rows: 0..0,
            in_parts: false,
            progress: Progress::default(),
            plan,
            buffers: &mut self.row_buffers
        })
    }

    /// [`decode`](Self::decode) the selected page into `out`, which must have
    /// at least [`output_buffer_size`](Self::output_buffer_size) bytes. Samples
    /// of more than a byte are in native byte order.
    pub fn decode_into(&mut self, out: &mut [u8]) -> Result<(), TiffDecoderErrors> {
        self.decode_headers()?;
        let region = self.whole_page()?;
        let image = self.image.as_ref().ok_or(NOT_READ)?;
        let depth = supported_depth(image)?;
        let size = self
            .output_buffer_size()
            .ok_or(TiffDecoderErrors::OverflowError("image size"))?;
        if out.len() < size {
            return Err(TiffDecoderErrors::TooSmallSize(size, out.len()));
        }
        self.run(region, Output::Image(depth), &mut out[..size])
    }

    /// [`decode`](Self::decode) the selected page into a buffer for each
    /// component of its [`colorspace`](Self::colorspace), such as one with all
    /// reds, one with all greens and one with all blues.
    ///
    /// Each needs at least `width * height` samples of type
    /// [`depth`](Self::depth), those of more than a byte are in native byte
    /// order. Files that store the components like this are decoded right into
    /// the buffers.
    pub fn decode_planes_into(
        &mut self, planes: &mut [&mut [u8]],
    ) -> Result<(), TiffDecoderErrors> {
        self.decode_headers()?;
        let region = self.whole_page()?;
        let image = self.image.as_ref().ok_or(NOT_READ)?;
        let depth = supported_depth(image)?;
        if planes.len() != image.colorspace.num_components() {
            return Err(TiffDecoderErrors::Static(
                "The number of planes is not the number of components",
            ));
        }
        let size = self
            .output_buffer_size()
            .ok_or(TiffDecoderErrors::OverflowError("image size"))?
            / planes.len();
        let mut buffers = Vec::with_capacity(planes.len());
        for plane in planes {
            let found = plane.len();
            let plane = plane
                .get_mut(..size)
                .ok_or(TiffDecoderErrors::TooSmallSize(size, found))?;
            buffers.push(plane);
        }

        let strict = self.options.strict_mode();
        if let Some(plans) = Plan::for_components(image, region, depth, strict)? {
            let parts = plans
                .iter()
                .zip(buffers)
                .flat_map(|(plan, out)| pixel_parts(plan, out))
                .collect();
            let size = size * plans.len();
            return run_parts(&mut self.container, image, &self.options, parts, size);
        }
        let plan = Plan::new(image, region, Output::Image(depth), strict)?;
        let total = size * buffers.len();
        let parts = match <[_; 1]>::try_from(buffers) {
            Ok([out]) => pixel_parts(&plan, out),
            Err(buffers) => component_parts(&plan, buffers),
        };
        run_parts(&mut self.container, image, &self.options, parts, total)
    }

    /// Decode the samples of the selected page as the file has them, all
    /// [`samples_per_pixel`](TiffInfo::samples_per_pixel) of them.
    ///
    /// They are not scaled and colors are not converted. The samples of a
    /// pixel are next to each other, for planar images as well, and subsampled
    /// YCbCr has the same number of all samples.
    pub fn decode_samples(&mut self) -> Result<TiffSamples, TiffDecoderErrors> {
        self.decode_headers()?;
        let region = self.whole_page()?;
        self.decode_samples_region(region)
    }

    /// [`decode_samples`](Self::decode_samples) for a part of the selected page
    pub fn decode_samples_region(
        &mut self, region: Region,
    ) -> Result<TiffSamples, TiffDecoderErrors> {
        self.decode_headers()?;
        let image = self.image.as_ref().ok_or(NOT_READ)?;
        // checks the region before anything is allocated for it
        Plan::new(image, region, Output::Samples, false)?
            .output_bytes()
            .ok_or(TiffDecoderErrors::OverflowError("image size"))?;
        let info = &image.info;
        let bits = info.bits_per_sample.iter().copied().max().unwrap_or(1);
        let count = region.width * region.height * info.samples_per_pixel;
        let mut samples = TiffSamples::zeroed(bits, info.sample_format, count).ok_or(
            TiffDecoderErrors::UnsupportedSamples(bits, info.sample_format),
        )?;
        self.run(region, Output::Samples, samples.as_bytes_mut())?;
        Ok(samples)
    }

    fn whole_page(&self) -> Result<Region, TiffDecoderErrors> {
        let (width, height) = self.dimensions().ok_or(NOT_READ)?;
        Ok(Region {
            x: 0,
            y: 0,
            width,
            height,
        })
    }

    /// Decode `region` into `out`, which has the right size
    fn run(
        &mut self, region: Region, output: Output, out: &mut [u8],
    ) -> Result<(), TiffDecoderErrors> {
        let image = self.image.as_ref().ok_or(NOT_READ)?;
        let plan = Plan::new(image, region, output, self.options.strict_mode())?;
        let size = out.len();
        run_parts(
            &mut self.container,
            image,
            &self.options,
            pixel_parts(&plan, out),
            size,
        )
    }
}

/// A band to decode, and where to
struct Part<'p, 'o> {
    plan: &'p Plan<'p>,
    band: usize,
    out: Target<'o>,
}

impl Part<'_, '_> {
    /// Let `decode` write the pixels, and put them where they belong
    fn fill<F>(&mut self, scratch: &mut Scratch, decode: F) -> Result<Progress, TiffDecoderErrors>
    where
        F: FnOnce(&mut [u8], &mut Scratch) -> Result<Progress, TiffDecoderErrors>,
    {
        match &mut self.out {
            Target::Pixels(out) => decode(out, scratch),
            Target::Components(out) => self.plan.split_band(self.band, out, scratch, decode),
        }
    }

    /// Decode the part from its compressed strips or tiles
    fn decode(
        &mut self, data: &mut [Vec<u8>], scratch: &mut Scratch,
    ) -> Result<Progress, TiffDecoderErrors> {
        let (plan, band) = (self.plan, self.band);
        self.fill(scratch, |out, scratch| {
            plan.decode_band(band, data, out, scratch)
        })
    }
}

/// All bands of `plan`, with whole pixels written to `out`
fn pixel_parts<'p, 'o>(plan: &'p Plan<'p>, mut out: &'o mut [u8]) -> Vec<Part<'p, 'o>> {
    plan.bands()
        .map(|band| {
            let (part, rest) = core::mem::take(&mut out).split_at_mut(plan.band_bytes(band));
            out = rest;
            Part {
                plan,
                band,
                out: Target::Pixels(part),
            }
        })
        .collect()
}

/// All bands of `plan`, with each component written to its own buffer
fn component_parts<'p, 'o>(plan: &'p Plan<'p>, mut out: Vec<&'o mut [u8]>) -> Vec<Part<'p, 'o>> {
    plan.bands()
        .map(|band| {
            let size = plan.band_bytes(band) / out.len();
            let components = out
                .iter_mut()
                .map(|out| {
                    let (part, rest) = core::mem::take(out).split_at_mut(size);
                    *out = rest;
                    part
                })
                .collect();
            Part {
                plan,
                band,
                out: Target::Components(components),
            }
        })
        .collect()
}

/// Decode `parts`, which are `size` bytes in total
fn run_parts<T: ZByteReaderTrait>(
    container: &mut Container<T>, image: &Image, options: &DecoderOptions, parts: Vec<Part>,
    size: usize,
) -> Result<(), TiffDecoderErrors> {
    let progress = match num_threads(image, options, parts.len(), size) {
        #[cfg(feature = "std")]
        threads @ 2.. => run_threaded(container, image, parts, threads)?,
        _ => run_single(container, image, parts)?,
    };
    progress.check()
}

/// Memory reused from one [`ScanlineDecodeSession`] to the next
#[derive(Default)]
struct RowBuffers {
    strip:   StripReader,
    scratch: Scratch,
    /// Compressed strips or tiles of a band
    data:    Vec<Vec<u8>>,
    /// The pixels of a band that is decompressed whole
    whole:   Vec<u8>
}

/// Reads the rows of a region of the selected page a few at a time, see
/// [`TiffDecoder::scanline_output`]
pub struct ScanlineDecodeSession<'a, T: ZByteReaderTrait> {
    container: &'a mut Container<T>,
    image:     &'a Image,
    plan:      Plan<'a>,
    buffers:   &'a mut RowBuffers,
    row_bytes: usize,
    height:    usize,
    /// Rows that were read
    scanline:  usize,
    /// Bands that were not started yet
    bands:     Range<usize>,
    /// Rows of the started band that were not read yet, counted from the first
    /// one that is in the region
    rows:      Range<usize>,
    /// These rows come from a strip that is decompressed along with them, and
    /// not from a band that was decompressed whole
    in_parts:  bool,
    progress:  Progress
}

impl<T: ZByteReaderTrait> ScanlineDecodeSession<'_, T> {
    /// Number of rows that were read
    #[must_use]
    pub const fn output_scanline(&self) -> usize {
        self.scanline
    }

    /// Bytes in one row
    #[must_use]
    pub const fn output_row_bytes(&self) -> usize {
        self.row_bytes
    }

    /// Number of rows there are, the height of the region
    #[must_use]
    pub const fn output_height(&self) -> usize {
        self.height
    }

    /// Read as many of the next rows as fit in `output`, one after the other
    /// without padding. The samples are those of
    /// [`decode_into`](TiffDecoder::decode_into).
    ///
    /// Returns how many rows were read, 0 if none are left or `output` is
    /// empty.
    ///
    /// # Errors
    /// [`TooSmallSize`](TiffDecoderErrors::TooSmallSize) if `output` is not
    /// empty and smaller than a row. Nothing is read then, and the session can
    /// go on with a larger one.
    ///
    /// Otherwise those of [`decode`](TiffDecoder::decode). If nothing could be
    /// decoded that is known only with the last rows, and the error comes after
    /// they were written to `output`. The session can't go on after such an
    /// error.
    pub fn read_scanlines(&mut self, output: &mut [u8]) -> Result<usize, TiffDecoderErrors> {
        let RowBuffers {
            strip,
            scratch,
            data,
            whole
        } = &mut *self.buffers;
        let row_bytes = self.row_bytes;
        if !output.is_empty() && output.len() < row_bytes {
            return Err(TiffDecoderErrors::TooSmallSize(row_bytes, output.len()));
        }
        let wanted = output.len().checked_div(row_bytes).unwrap_or(0);
        let mut read = 0;
        while read < wanted {
            if self.rows.is_empty() {
                let Some(band) = self.bands.next() else {
                    break;
                };
                let rows = self.plan.rows(band).len();
                self.in_parts = self.plan.start_strip(band, strip);
                if !self.in_parts {
                    read_band(self.container, self.image, &self.plan, band, data)?;
                    // right to the caller, if all rows of the band are asked for
                    let fits = rows <= wanted - read;
                    let out = if fits {
                        &mut output[read * row_bytes..][..rows * row_bytes]
                    } else {
                        whole.resize(rows * row_bytes, 0);
                        &mut whole[..]
                    };
                    let decoded = self.plan.decode_band(band, data, out, scratch)?;
                    self.progress.merge(decoded);
                    if fits {
                        read += rows;
                        continue;
                    }
                }
                self.rows = 0..rows;
            }
            let count = self.rows.len().min(wanted - read);
            let out = &mut output[read * row_bytes..][..count * row_bytes];
            if self.in_parts {
                let (written, stop) = strip.read(self.container, out)?;
                let decoded = self.plan.finish_rows(written, stop, out, scratch)?;
                self.progress.merge(decoded);
            } else {
                out.copy_from_slice(&whole[self.rows.start * row_bytes..][..out.len()]);
            }
            self.rows.start += count;
            read += count;
        }
        self.scanline += read;
        if read > 0 && self.scanline == self.height {
            self.progress.check()?;
        }
        Ok(read)
    }
}

#[cfg(not(feature = "std"))]
fn num_threads(_: &Image, _: &DecoderOptions, _: usize, _: usize) -> usize {
    1
}

#[cfg(feature = "std")]
fn num_threads(image: &Image, options: &DecoderOptions, parts: usize, size: usize) -> usize {
    // copying is limited by memory, more threads do not help
    if size < MIN_THREADED_BYTES || image.info.compression == crate::Compression::None {
        return 1;
    }
    usize::from(options.num_threads())
        .min(std::thread::available_parallelism().map_or(1, core::num::NonZero::get))
        .min(parts)
}

const NOT_READ: TiffDecoderErrors =
    TiffDecoderErrors::Static("No page is selected, call decode_headers first");

fn supported_depth(image: &Image) -> Result<BitDepth, TiffDecoderErrors> {
    // the more useful of the two errors
    Decompressor::supports(image.info.compression)?;
    image.depth.ok_or_else(|| {
        let bits = image.info.bits_per_sample.iter().copied().max();
        TiffDecoderErrors::UnsupportedSamples(bits.unwrap_or(0), image.info.sample_format)
    })
}

/// Read the compressed strips or tiles of a band
fn read_band<T: ZByteReaderTrait>(
    container: &mut Container<T>, image: &Image, plan: &Plan, band: usize, data: &mut Vec<Vec<u8>>,
) -> Result<(), TiffDecoderErrors> {
    let mut used = 0;
    for index in plan.chunks_of(band) {
        if data.len() == used {
            data.push(Vec::new());
        }
        data[used].clear();
        if let Some((offset, length)) = image.chunk_location(index) {
            container.read_at(offset, length, &mut data[used])?;
        }
        used += 1;
    }
    data.truncate(used);
    Ok(())
}

fn run_single<T: ZByteReaderTrait>(
    container: &mut Container<T>, image: &Image, parts: Vec<Part>,
) -> Result<Progress, TiffDecoderErrors> {
    let mut scratch = Scratch::default();
    let mut data = Vec::new();
    let mut progress = Progress::default();
    for mut part in parts {
        let plan = part.plan;
        progress.merge(if let Some(offset) = plan.uncompressed_rows(part.band) {
            part.fill(&mut scratch, |out, scratch| {
                let read = container.read_into(offset, out)?;
                plan.finish_uncompressed(read, out, scratch)
            })?
        } else {
            read_band(container, image, plan, part.band, &mut data)?;
            part.decode(&mut data, &mut scratch)?
        });
    }
    Ok(progress)
}

/// Decode on `threads` threads, while this one reads from the file
#[cfg(feature = "std")]
fn run_threaded<T: ZByteReaderTrait>(
    container: &mut Container<T>, image: &Image, parts: Vec<Part>, threads: usize,
) -> Result<Progress, TiffDecoderErrors> {
    use std::sync::mpsc::sync_channel;
    use std::sync::Mutex;

    // bounded, so that only a few bands are in memory
    let (sender, receiver) = sync_channel::<(Part, Vec<Vec<u8>>)>(threads);
    let receiver = Mutex::new(receiver);
    let result = Mutex::new(Ok(Progress::default()));

    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut scratch = Scratch::default();
                loop {
                    let job = receiver.lock().unwrap().recv();
                    let Ok((mut part, mut data)) = job else {
                        return;
                    };
                    // after an error the jobs that are left are only taken
                    if result.lock().unwrap().is_err() {
                        continue;
                    }
                    let decoded = part.decode(&mut data, &mut scratch);
                    let mut result = result.lock().unwrap();
                    match (&mut *result, decoded) {
                        (Ok(all), Ok(progress)) => all.merge(progress),
                        (Ok(_), Err(e)) => *result = Err(e),
                        (Err(_), _) => {}
                    }
                }
            });
        }
        for part in parts {
            let mut data = Vec::new();
            if let Err(e) = read_band(container, image, part.plan, part.band, &mut data) {
                *result.lock().unwrap() = Err(e);
            }
            if result.lock().unwrap().is_err() || sender.send((part, data)).is_err() {
                break;
            }
        }
        // ends the threads
        drop(sender);
    });
    result.into_inner().unwrap()
}
