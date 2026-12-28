/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! The PNG and APNG encoder.

use alloc::vec;
use alloc::vec::Vec;

use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::{ZByteIoError, ZByteWriterTrait, ZWriter};
use zune_core::colorspace::ColorSpace;
use zune_core::options::{EncoderOptions, PngCompression};
use zune_inflate::{DeflateEncoder, DeflateEncodingOptions};

use crate::apng::{BlendOp, DisposeOp, FrameInfo};
use crate::constants::PNG_SIGNATURE;
use crate::decoder::PngChunk;
use crate::enums::{FilterMethod, PngChunkType};
use crate::filters::{filter_row_adaptive, filter_scanline};
use crate::headers::writers::{
    write_chunk, write_exif, write_gamma, write_header_fn, write_iccp, write_iend, write_ihdr,
    write_phys, write_plte, write_trns
};

/// The deflate level used for each PNG compression setting.
fn deflate_level(compression: PngCompression) -> u8 {
    match compression {
        PngCompression::NoCompression => 0,
        PngCompression::Fastest => 1,
        PngCompression::Fast => 3,
        PngCompression::Balanced => 6,
        PngCompression::High => 9
    }
}

/// Image data is split into chunks of this size, like libpng does.
const IDAT_CHUNK_SIZE: usize = 8192;
/// The largest width, height, sequence number or play count PNG allows.
const PNG_MAX_U31: usize = (1 << 31) - 1;

/// How an animated PNG plays, set with [`PngEncoder::set_animation`].
#[derive(Copy, Clone, Debug)]
struct Animation {
    num_plays:   u32,
    first_frame: FrameInfo
}

/// Encodes images as PNG or animated PNG (APNG).
///
/// The encoder takes the pixels and an [`EncoderOptions`] describing them, and
/// writes a complete PNG file with [`encode`](Self::encode).
///
/// ```
/// use zune_core::bit_depth::BitDepth;
/// use zune_core::colorspace::ColorSpace;
/// use zune_core::options::{EncoderOptions, PngCompression};
/// use zune_png::PngEncoder;
///
/// let (width, height) = (64, 48);
/// let pixels = vec![200_u8; width * height * 3];
/// let options = EncoderOptions::new(width, height, ColorSpace::RGB, BitDepth::Eight)
///     .set_png_compression_level(PngCompression::High);
///
/// let mut png = Vec::new();
/// PngEncoder::new(&pixels, options).encode(&mut png).unwrap();
/// ```
///
/// # Pixels
///
/// `data` holds the pixels row by row, top to bottom, with the samples of each
/// pixel interleaved (`RGBRGB...`), and no padding between rows: exactly
/// `width * height * components * bytes per sample` bytes.
///
/// | Colorspace | PNG color type      |
/// |------------|---------------------|
/// | `Luma`     | grayscale           |
/// | `LumaA`    | grayscale and alpha |
/// | `RGB`      | truecolor           |
/// | `RGBA`     | truecolor and alpha |
///
/// The depth can be `BitDepth::Eight` or `BitDepth::Sixteen`. 16 bit samples
/// are given as bytes in **big endian** order, as PNG stores them, so they can be
/// written without converting: a `u16` slice can be turned into bytes with
/// `flat_map(|s| s.to_be_bytes())`.
///
/// Indexed images are written with [`set_palette`](Self::set_palette).
///
/// # Compression
///
/// Each row is filtered before compressing: it is stored as its difference from
/// a prediction made from the pixels to its left and above, and the result is
/// compressed with DEFLATE. How rows are filtered depends on the compression
/// level:
///
/// - `NoCompression`: not filtered, since stored data cannot get smaller
/// - `Fastest` and `Fast`: every row with the Up filter (its difference from the
///   row above), which is cheap
/// - `Balanced` and `High`: every row with the filter (none, sub, up, average or
///   Paeth) whose output is smallest, as libpng does, which compresses most
///   images 3 to 8% better
///
/// How hard it is compressed is set with
/// [`EncoderOptions::set_png_compression_level`]; see
/// [`PngCompression`] for the trade-off. The default is
/// [`PngCompression::Balanced`].
///
/// # Metadata
///
/// - [`add_icc_profile`](Self::add_icc_profile): an ICC color profile (`iCCP`)
/// - [`add_exif_segment`](Self::add_exif_segment): EXIF data (`eXIf`)
/// - [`set_physical_size`](Self::set_physical_size): pixel density (`pHYs`)
/// - [`add_text`](Self::add_text): a keyword and its text (`tEXt`)
/// - [`set_palette`](Self::set_palette) and [`set_trns`](Self::set_trns):
///   palette and palette transparency (`PLTE`, `tRNS`)
///
/// # Animation
///
/// [`set_animation`](Self::set_animation) and [`add_frame`](Self::add_frame)
/// make an animated PNG; see `set_animation` for an example.
#[derive(Default)]
pub struct PngEncoder<'a> {
    pub(crate) options:         EncoderOptions,
    pub(crate) data:            &'a [u8],
    pub(crate) row_filter:      FilterMethod,
    pub(crate) encoded_chunks:  Vec<u8>,
    pub(crate) gamma:           Option<f32>,
    pub(crate) exif:            Option<&'a [u8]>,
    pub(crate) icc:             Option<&'a [u8]>,
    // indexed images (PLTE + tRNS) and physical pixel size (pHYs)
    pub(crate) palette:         Option<&'a [[u8; 3]]>,
    pub(crate) trns:            Option<&'a [u8]>,
    pub(crate) phys:            Option<(u32, u32, u8)>,
    text:                       Vec<(&'a [u8], &'a [u8])>,
    animation:                  Option<Animation>,
    frames:                     Vec<(&'a [u8], FrameInfo)>
}

impl<'a> PngEncoder<'a> {
    /// Create an encoder for the image in `data`, described by `options`
    /// (width, height, colorspace, depth and compression level).
    ///
    /// See the [type documentation](Self) for how `data` is laid out. 16 bit
    /// samples must be big endian.
    pub fn new(data: &'a [u8], options: EncoderOptions) -> PngEncoder<'a> {
        PngEncoder {
            options,
            data,
            row_filter: FilterMethod::None,
            ..Default::default()
        }
    }

    /// Write an indexed (palette) image: `data` holds one 8 bit palette index per
    /// pixel, so the colorspace must be `Luma` with depth 8. The palette has 1 to
    /// 256 RGB entries. Alpha for the entries is set with
    /// [`set_trns`](Self::set_trns).
    pub fn set_palette(&mut self, palette: &'a [[u8; 3]]) {
        self.palette = Some(palette);
    }
    /// Alpha (`tRNS` chunk) for the first palette entries of an image written with
    /// [`set_palette`](Self::set_palette); it may be shorter than the palette,
    /// and the entries after it are opaque.
    pub fn set_trns(&mut self, alpha: &'a [u8]) {
        self.trns = Some(alpha).filter(|a| !a.is_empty());
    }

    /// Physical pixel size (`pHYs`): pixels per unit along x and y. `unit` is 1
    /// for metres, or 0 when only the aspect ratio is known. 300 DPI is 11811
    /// pixels per metre.
    pub fn set_physical_size(&mut self, x: u32, y: u32, unit: u8) {
        self.phys = Some((x, y, unit));
    }

    /// Add EXIF data, written as an `eXIf` chunk. `exif` is the TIFF structure,
    /// starting with `II` or `MM`, without the `Exif\0\0` prefix JPEG uses.
    pub fn add_exif_segment(&mut self, exif: &'a [u8]) {
        self.exif = Some(exif);
    }

    /// Add an ICC color profile, which will be compressed and written as an `iCCP`
    /// chunk.
    pub fn add_icc_profile(&mut self, icc: &'a [u8]) {
        self.icc = Some(icc).filter(|x| !x.is_empty());
    }

    /// Add a text chunk (`tEXt`), such as `Author` or the `Thumb::URI` of a
    /// thumbnail. Call it once for each keyword; the chunks are written in order,
    /// before the image data.
    ///
    /// Both are Latin-1, which for ASCII is the same as UTF-8. `keyword` is 1 to 79
    /// printable characters, without spaces at the start, at the end or in a row.
    /// `text` can be empty, has no null bytes, and uses `\n` for line breaks.
    /// Otherwise [`encode`](Self::encode) returns an error.
    pub fn add_text(&mut self, keyword: &'a [u8], text: &'a [u8]) {
        self.text.push((keyword, text));
    }

    /// Make the output an animated PNG (APNG).
    ///
    /// The image given to [`new`](Self::new) is the default image, which viewers
    /// without APNG support show. By default it is also the first frame of the
    /// animation, shown for `first_frame.delay_num / first_frame.delay_denom`
    /// seconds and drawn with its `dispose_op` and `blend_op`. Its size and
    /// offset are the whole image, whatever `first_frame` says. With
    /// `first_frame.is_part_of_seq` set to `false`, the default image is not part
    /// of the animation, and at least one frame must be added.
    ///
    /// More frames are added with [`add_frame`](Self::add_frame). `num_plays` is
    /// how many times the animation plays, 0 for forever.
    ///
    /// ```
    /// use zune_core::bit_depth::BitDepth;
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_core::options::EncoderOptions;
    /// use zune_png::{FrameInfo, PngEncoder};
    ///
    /// let (width, height) = (32, 32);
    /// let options = EncoderOptions::new(width, height, ColorSpace::RGBA, BitDepth::Eight);
    ///
    /// // the first frame: the whole image, red
    /// let red = [255_u8, 0, 0, 255].repeat(width * height);
    /// // the second frame: a blue 8x8 square drawn at (12, 12)
    /// let blue = [0_u8, 0, 255, 255].repeat(8 * 8);
    /// let mut square = FrameInfo::new(8, 8, 1, 2);
    /// square.x_offset = 12;
    /// square.y_offset = 12;
    ///
    /// let mut encoder = PngEncoder::new(&red, options);
    /// // each frame is shown for half a second, forever
    /// encoder.set_animation(0, FrameInfo::new(width, height, 1, 2));
    /// encoder.add_frame(&blue, square);
    ///
    /// let mut apng = Vec::new();
    /// encoder.encode(&mut apng).unwrap();
    /// ```
    pub fn set_animation(&mut self, num_plays: u32, first_frame: FrameInfo) {
        self.animation = Some(Animation {
            num_plays,
            first_frame
        });
    }

    /// Add a frame to an animated PNG, after the frames added so far. Call
    /// [`set_animation`](Self::set_animation) too.
    ///
    /// `data` holds the frame's pixels, `frame.width` by `frame.height`, laid out
    /// like the image given to [`new`](Self::new) and in the same colorspace and
    /// depth. The frame is drawn at `frame.x_offset, frame.y_offset`, and must fit
    /// inside the image. It is shown for `frame.delay_num / frame.delay_denom`
    /// seconds (a denominator of 0 means 100), then disposed of with
    /// `frame.dispose_op`. `frame.blend_op` decides whether it replaces what is
    /// below it (`Source`) or is alpha blended onto it (`Over`).
    ///
    /// `frame.seq_number` and `frame.is_part_of_seq` are ignored, so the
    /// [`FrameInfo`] of a decoded frame can be passed as is.
    pub fn add_frame(&mut self, data: &'a [u8], frame: FrameInfo) {
        self.frames.push((data, frame));
    }

    /// Write the PNG signature and every chunk before the image data: `IHDR`,
    /// `acTL` for animations, and the metadata chunks.
    ///
    /// [`encode`](Self::encode) calls this; it is only needed to write the
    /// headers on their own.
    ///
    /// # Errors
    ///
    /// If writing fails, the palette is empty, has more than 256 entries, or
    /// has fewer entries than `tRNS` values, or a text chunk is not valid (see
    /// [`add_text`](Self::add_text)).
    pub fn encode_headers<T: ZByteWriterTrait>(
        &self, writer: &mut ZWriter<T>
    ) -> Result<(), ZByteIoError> {
        if !self.text.iter().all(|(keyword, text)| is_valid_text(keyword, text)) {
            return Err(ZByteIoError::Generic("Invalid keyword or text in a text chunk"));
        }
        // write signature
        writer.write_u64_be(PNG_SIGNATURE);
        // write ihdr
        write_header_fn(self, writer, b"IHDR", write_ihdr)?;

        if let Some(animation) = self.animation {
            let num_frames = self.frames.len() + usize::from(animation.first_frame.is_part_of_seq);
            let mut actl = [0_u8; 8];
            actl[..4].copy_from_slice(&(num_frames as u32).to_be_bytes());
            actl[4..].copy_from_slice(&animation.num_plays.to_be_bytes());
            write_chunk_bytes(*b"acTL", &actl, writer)?;
        }

        // gAMA and iCCP must come before PLTE and IDAT
        if self.gamma.is_some() {
            write_header_fn(self, writer, b"gAMA", write_gamma)?;
        }
        if self.icc.is_some() {
            write_header_fn(self, writer, b"iCCP", write_iccp)?;
        }

        // extra headers
        // need to check their existence because  write_header_fn will do
        // some writing even if they don't exist
        if let Some(p) = self.palette {
            if p.is_empty() || p.len() > 256 || self.trns.is_some_and(|t| t.len() > p.len()) {
                return Err(ZByteIoError::Generic("Invalid palette"));
            }
            write_header_fn(self, writer, b"PLTE", write_plte)?;
            if self.trns.is_some() {
                write_header_fn(self, writer, b"tRNS", write_trns)?;
            }
        }
        if self.phys.is_some() {
            write_header_fn(self, writer, b"pHYs", write_phys)?;
        }
        if self.exif.is_some() {
            write_header_fn(self, writer, b"eXIf", write_exif)?;
        }
        for (keyword, text) in &self.text {
            write_chunk_bytes(*b"tEXt", &[*keyword, *text].join(&0), writer)?;
        }
        Ok(())
    }

    /// Encode the image and write the PNG file to `sink`, returning the number of
    /// bytes written.
    ///
    /// `sink` can be a `&mut Vec<u8>`, or, with the `std` feature, anything that
    /// implements `std::io::Write`, such as a file.
    ///
    /// # Errors
    ///
    /// - `data` is not `width * height * components * bytes per sample` long
    /// - the width or height is 0 or more than 2³¹ - 1
    /// - the colorspace is not `Luma`, `LumaA`, `RGB` or `RGBA`, or the depth is
    ///   not 8 or 16 bits
    /// - a palette is set for an image that is not 8 bit `Luma`, or is invalid
    /// - a text chunk is not valid (see [`add_text`](Self::add_text))
    /// - an animation frame does not fit in the image, or its data is the wrong
    ///   size, or frames were added without
    ///   [`set_animation`](Self::set_animation)
    /// - writing to `sink` fails
    pub fn encode<T: ZByteWriterTrait>(&mut self, sink: T) -> Result<usize, ZByteIoError> {
        self.validate()?;
        let mut writer = ZWriter::new(sink);

        self.encode_headers(&mut writer)?;

        // the default image, and the first frame unless it is left out
        let mut sequence_number = 0_u32;
        if let Some(animation) = self.animation {
            if animation.first_frame.is_part_of_seq {
                let mut first = animation.first_frame;
                first.width = self.options.width();
                first.height = self.options.height();
                first.x_offset = 0;
                first.y_offset = 0;
                write_fctl(&first, sequence_number, &mut writer)?;
                sequence_number += 1;
            }
        }
        self.add_filters();
        self.write_idat_chunks(&mut writer)?;

        for (data, frame) in &self.frames {
            write_fctl(frame, sequence_number, &mut writer)?;
            sequence_number += 1;
            let compressed = compress_image(data, frame.width, frame.height, &self.options);
            let mut fdat = Vec::with_capacity(IDAT_CHUNK_SIZE + 4);
            for piece in compressed.chunks(IDAT_CHUNK_SIZE) {
                fdat.clear();
                fdat.extend_from_slice(&sequence_number.to_be_bytes());
                fdat.extend_from_slice(piece);
                write_chunk_bytes(*b"fdAT", &fdat, &mut writer)?;
                sequence_number += 1;
            }
        }

        write_header_fn(self, &mut writer, b"IEND", write_iend)?;

        Ok(writer.bytes_written())
    }

    /// Check everything [`encode`](Self::encode) needs before writing anything.
    fn validate(&self) -> Result<(), ZByteIoError> {
        let (width, height) = (self.options.width(), self.options.height());
        if width == 0 || height == 0 || width > PNG_MAX_U31 || height > PNG_MAX_U31 {
            return Err(ZByteIoError::Generic(
                "PNG width and height must be between 1 and 2^31 - 1"
            ));
        }
        if !matches!(
            self.options.colorspace(),
            ColorSpace::Luma | ColorSpace::LumaA | ColorSpace::RGB | ColorSpace::RGBA
        ) {
            return Err(ZByteIoError::Generic(
                "PNG can only encode the Luma, LumaA, RGB and RGBA colorspaces"
            ));
        }
        if !matches!(self.options.depth(), BitDepth::Eight | BitDepth::Sixteen) {
            return Err(ZByteIoError::Generic("PNG can only encode 8 and 16 bit samples"));
        }
        if self.palette.is_some()
            && (self.options.colorspace() != ColorSpace::Luma || self.options.depth() != BitDepth::Eight)
        {
            return Err(ZByteIoError::Generic(
                "A palette image must be 8 bit Luma, one index per pixel"
            ));
        }
        let expected = image_size(width, height, &self.options)?;
        if self.data.len() != expected {
            return Err(ZByteIoError::NotEnoughBytes(expected, self.data.len()));
        }

        if !self.frames.is_empty() && self.animation.is_none() {
            return Err(ZByteIoError::Generic(
                "Frames were added with add_frame, but set_animation was not called"
            ));
        }
        if let Some(animation) = self.animation {
            if !animation.first_frame.is_part_of_seq && self.frames.is_empty() {
                return Err(ZByteIoError::Generic(
                    "An animation without the default image needs at least one frame"
                ));
            }
            if animation.num_plays as usize > PNG_MAX_U31 {
                return Err(ZByteIoError::Generic("num_plays must be at most 2^31 - 1"));
            }
        }
        for (data, frame) in &self.frames {
            let fits = frame.width > 0
                && frame.height > 0
                && frame.x_offset.checked_add(frame.width).is_some_and(|r| r <= width)
                && frame.y_offset.checked_add(frame.height).is_some_and(|b| b <= height);
            if !fits {
                return Err(ZByteIoError::Generic(
                    "An animation frame is empty or does not fit inside the image"
                ));
            }
            let expected = image_size(frame.width, frame.height, &self.options)?;
            if data.len() != expected {
                return Err(ZByteIoError::NotEnoughBytes(expected, data.len()));
            }
        }
        Ok(())
    }

    fn add_filters(&mut self) {
        self.encoded_chunks = compress_image(
            self.data,
            self.options.width(),
            self.options.height(),
            &self.options
        );
    }

    fn write_idat_chunks<T: ZByteWriterTrait>(
        &self, writer: &mut ZWriter<T>
    ) -> Result<(), ZByteIoError> {
        debug_assert!(!self.encoded_chunks.is_empty());
        for chunk in self.encoded_chunks.chunks(IDAT_CHUNK_SIZE) {
            write_chunk_bytes(*b"IDAT", chunk, writer)?;
        }
        Ok(())
    }
}

impl FrameInfo {
    /// Describe an animation frame of `width` by `height` pixels at the top left
    /// of the image, shown for `delay_num / delay_denom` seconds, drawn over what
    /// is below it (`BlendOp::Source`) and left in place afterwards
    /// (`DisposeOp::None`).
    ///
    /// Set `x_offset` and `y_offset` to place it elsewhere, and `dispose_op` and
    /// `blend_op` to change how it is drawn. See
    /// [`PngEncoder::add_frame`].
    pub fn new(width: usize, height: usize, delay_num: u16, delay_denom: u16) -> FrameInfo {
        FrameInfo {
            seq_number: 0,
            width,
            height,
            x_offset: 0,
            y_offset: 0,
            delay_num,
            delay_denom,
            dispose_op: DisposeOp::None,
            blend_op: BlendOp::Source,
            is_part_of_seq: true
        }
    }
}

/// Bytes in a `width` by `height` image in the options' colorspace and depth.
fn image_size(width: usize, height: usize, options: &EncoderOptions) -> Result<usize, ZByteIoError> {
    width
        .checked_mul(height)
        .and_then(|p| p.checked_mul(options.depth().size_of()))
        .and_then(|p| p.checked_mul(options.colorspace().num_components()))
        .ok_or(ZByteIoError::Generic("Image size overflows usize"))
}

/// Whether PNG allows `keyword` and `text` in a `tEXt` chunk.
fn is_valid_text(keyword: &[u8], text: &[u8]) -> bool {
    (1..=79).contains(&keyword.len())
        && keyword.iter().all(|c| matches!(c, 32..=126 | 161..=255))
        // no spaces at the start, at the end or in a row
        && keyword.split(|c| *c == b' ').all(|word| !word.is_empty())
        && !text.contains(&0)
        && keyword.len() + 1 + text.len() <= PNG_MAX_U31
}

/// Filter each row of an image and compress the result as a zlib stream.
fn compress_image(data: &[u8], width: usize, height: usize, options: &EncoderOptions) -> Vec<u8> {
    let components = options.colorspace().num_components() * options.depth().size_of();
    let row_size = width * components;
    // each row is the filter type, then the filtered row
    let mut filtered = vec![0_u8; (row_size + 1) * height];

    let level = deflate_level(options.png_compression_level());
    // the row above the first is all zeros
    let zeros = vec![0_u8; row_size];
    let mut previous_row: &[u8] = &zeros;
    let mut scratch: [Vec<u8>; 5] = Default::default();
    for (row, out) in data.chunks_exact(row_size).zip(filtered.chunks_exact_mut(row_size + 1)) {
        match options.png_compression_level() {
            // filtering cannot make stored data smaller
            PngCompression::NoCompression => {
                filter_scanline(row, previous_row, out, FilterMethod::None, components)
            }
            // the fast levels use the cheapest filter that helps
            PngCompression::Fastest | PngCompression::Fast => {
                filter_scanline(row, previous_row, out, FilterMethod::Up, components)
            }
            PngCompression::Balanced | PngCompression::High => {
                filter_row_adaptive(row, previous_row, out, components, &mut scratch)
            }
        }
        previous_row = row;
    }
    let deflate_options = DeflateEncodingOptions::default().set_level(level);
    DeflateEncoder::new_with_options(&filtered, deflate_options).encode_zlib()
}

fn write_chunk_bytes<T: ZByteWriterTrait>(
    name: [u8; 4], data: &[u8], writer: &mut ZWriter<T>
) -> Result<(), ZByteIoError> {
    let chunk = PngChunk {
        length:     data.len(),
        chunk_type: PngChunkType::IDAT, // not used when writing
        chunk:      name
    };
    write_chunk(chunk, data, writer)
}

/// Write an `fcTL` (frame control) chunk.
fn write_fctl<T: ZByteWriterTrait>(
    frame: &FrameInfo, sequence_number: u32, writer: &mut ZWriter<T>
) -> Result<(), ZByteIoError> {
    let mut fctl = Vec::with_capacity(26);
    fctl.extend_from_slice(&sequence_number.to_be_bytes());
    for value in [frame.width, frame.height, frame.x_offset, frame.y_offset] {
        fctl.extend_from_slice(&(value as u32).to_be_bytes());
    }
    fctl.extend_from_slice(&frame.delay_num.to_be_bytes());
    fctl.extend_from_slice(&frame.delay_denom.to_be_bytes());
    fctl.push(match frame.dispose_op {
        DisposeOp::None => 0,
        DisposeOp::Background => 1,
        DisposeOp::Previous => 2
    });
    fctl.push(match frame.blend_op {
        BlendOp::Source => 0,
        BlendOp::Over => 1
    });
    write_chunk_bytes(*b"fcTL", &fctl, writer)
}

#[test]
fn test_simple_write() {
    use zune_core::bit_depth::BitDepth;
    use zune_core::bytestream::ZCursor;
    use zune_core::colorspace::ColorSpace;

    use crate::PngDecoder;

    let width = 40;
    let height = 10;
    let data = vec![100; width * height];

    let options = EncoderOptions::default()
        .set_colorspace(ColorSpace::Luma)
        .set_width(40)
        .set_height(10)
        .set_depth(BitDepth::Eight);

    let mut encoder = PngEncoder::new(&data, options);
    let mut sink = vec![];

    let _ = encoder.encode(&mut sink).unwrap();
    let mut hello = PngDecoder::new(ZCursor::new(&sink));
    let bytes = hello.decode_raw().unwrap();
    assert_eq!(&data, &bytes);
}

#[test]
fn test_palette_write() {
    use zune_core::bit_depth::BitDepth;
    use zune_core::bytestream::ZCursor;
    use zune_core::colorspace::ColorSpace;

    use crate::PngDecoder;

    let palette = [[255, 0, 0], [0, 255, 0], [0, 0, 255]];
    let alpha = [128];
    let data: Vec<u8> = (0..12).map(|i| (i % 3) as u8).collect();
    let options = EncoderOptions::default()
        .set_colorspace(ColorSpace::Luma)
        .set_width(4)
        .set_height(3)
        .set_depth(BitDepth::Eight);
    let mut encoder = PngEncoder::new(&data, options);
    encoder.set_palette(&palette);
    encoder.set_trns(&alpha);
    encoder.set_physical_size(3780, 3780, 1);
    let mut sink = vec![];
    encoder.encode(&mut sink).unwrap();
    assert_eq!(sink[25], 3);
    let mut d = PngDecoder::new(ZCursor::new(&sink));
    let px = d.decode_raw().unwrap();
    assert_eq!(d.colorspace(), Some(ColorSpace::RGBA));
    assert_eq!(&px[..12], &[255, 0, 0, 128, 0, 255, 0, 255, 0, 0, 255, 255]);
}

#[test]
fn test_text_round_trip() {
    use zune_core::bytestream::ZCursor;

    use crate::PngDecoder;

    let options = EncoderOptions::new(4, 3, ColorSpace::Luma, BitDepth::Eight);
    let long_keyword = [b'k'; 79];
    let chunks: [(&[u8], &[u8]); 4] = [
        (b"Thumb::URI", b"file:///home/user/photo.jpg"),
        (b"Thumb::MTime", b"1704700800"),
        (b"Comment", b""),
        (&long_keyword, b"caf\xe9\nsecond line")
    ];

    let data = [100; 4 * 3];
    let mut encoder = PngEncoder::new(&data, options);
    for (keyword, text) in chunks {
        encoder.add_text(keyword, text);
    }
    let mut sink = vec![];
    encoder.encode(&mut sink).unwrap();

    let mut decoder = PngDecoder::new(ZCursor::new(&sink));
    assert_eq!(decoder.decode_raw().unwrap(), data);
    let decoded = &decoder.info().unwrap().text_chunk;
    assert_eq!(decoded.len(), chunks.len());
    for (chunk, (keyword, text)) in decoded.iter().zip(chunks) {
        assert_eq!((&chunk.keyword[..], &chunk.text[..]), (keyword, text));
    }
}

#[test]
fn test_invalid_text_is_an_error() {
    let options = EncoderOptions::new(4, 3, ColorSpace::Luma, BitDepth::Eight);
    let too_long = [b'k'; 80];
    let chunks: [(&[u8], &[u8]); 8] = [
        (b"", b"text"),
        (&too_long, b"text"),
        (b" Title", b"text"),
        (b"Title ", b"text"),
        (b"Two  spaces", b"text"),
        (b"Line\nbreak", b"text"),
        (b"Nu\0l", b"text"),
        (b"Title", b"nu\0l")
    ];
    for (keyword, text) in chunks {
        let mut encoder = PngEncoder::new(&[100; 4 * 3], options);
        encoder.add_text(keyword, text);
        let mut sink = vec![];
        assert!(encoder.encode(&mut sink).is_err(), "{keyword:?} {text:?}");
        assert!(sink.is_empty());
    }
}

#[test]
fn test_icc_profile_round_trip() {
    use zune_core::bit_depth::BitDepth;
    use zune_core::bytestream::ZCursor;
    use zune_core::colorspace::ColorSpace;

    use crate::PngDecoder;

    let data = vec![100; 4 * 3 * 3];
    let icc: Vec<u8> = (0..=255).cycle().take(3000).collect();
    let options = EncoderOptions::default()
        .set_colorspace(ColorSpace::RGB)
        .set_width(4)
        .set_height(3)
        .set_depth(BitDepth::Eight);

    let mut encoder = PngEncoder::new(&data, options);
    encoder.add_icc_profile(&icc);
    let mut sink = vec![];
    encoder.encode(&mut sink).unwrap();

    let mut decoder = PngDecoder::new(ZCursor::new(&sink));
    let pixels = decoder.decode_raw().unwrap();
    assert_eq!(pixels, data);
    assert_eq!(decoder.info().unwrap().icc_profile.as_deref(), Some(icc.as_slice()));
}
