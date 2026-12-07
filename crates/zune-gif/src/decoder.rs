/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use alloc::vec;
use alloc::vec::Vec;

use zune_core::bytestream::{ZByteReaderTrait, ZReader};
use zune_core::colorspace::ColorSpace;
use zune_core::log::{trace, warn};
use zune_core::options::DecoderOptions;

use crate::constants::{
    color_table_entries, disposal_bits, ANIMEXTS_APPLICATION, APPLICATION_BLOCK_SIZE,
    APPLICATION_LABEL, BLOCK_TERMINATOR, COLOR_TABLE_FLAG, EXTENSION_INTRODUCER, GIF87A_SIGNATURE,
    GIF89A_SIGNATURE, GRAPHIC_CONTROL_BLOCK_SIZE, GRAPHIC_CONTROL_LABEL, IMAGE_DESCRIPTOR_SIZE,
    IMAGE_SEPARATOR, INTERLACE_FLAG, LOOP_SUB_BLOCK_ID, LOOP_SUB_BLOCK_SIZE,
    MAX_LENIENT_LZW_CODE_SIZE, MAX_LZW_CODE_SIZE, MIN_LZW_CODE_SIZE, NETSCAPE_APPLICATION, TRAILER,
    TRANSPARENT_COLOR_FLAG,
};
use crate::enums::{DisposalMethod, FrameInfo};
use crate::errors::GifDecoderErrors;
use crate::lzw::{LzwDecoder, LzwEnd, OUTPUT_SLACK};

/// Values from the most recent graphic control extension, applying to the
/// next image
#[derive(Copy, Clone, Default)]
struct GraphicControl {
    disposal: DisposalMethod,
    transparent: Option<u8>,
    delay: u16,
}

/// A GIF decoder.
///
/// Every frame decodes to the complete image, the canvas, with the frames
/// before it drawn and disposed of as the file says. Frames are decoded one at
/// a time onto a canvas the caller owns and passes back for every frame, so
/// decoding an animation needs memory for one canvas, whatever the number of
/// frames.
///
/// The canvas is RGB, or RGBA if any pixel can be transparent: a frame has a
/// transparent color, is cleared to the background, or the first frame does
/// not cover the canvas. See [`colorspace`](Self::colorspace).
///
/// # Example
/// ```no_run
/// use zune_core::bytestream::ZCursor;
/// use zune_gif::GifDecoder;
///
/// let data = std::fs::read("animation.gif").unwrap();
/// let mut decoder = GifDecoder::new(ZCursor::new(&data));
/// decoder.decode_headers().unwrap();
///
/// let mut canvas = vec![0; decoder.output_buffer_size().unwrap()];
/// while decoder.more_frames() {
///     // reads up to the next frame, so its information is available
///     decoder.decode_headers().unwrap();
///     let info = decoder.frame_info().unwrap();
///     // draws the frame over the previous one; canvas is now the whole image
///     decoder.decode_into(&mut canvas).unwrap();
///     println!("frame shown for {} ms", u32::from(info.delay) * 10);
/// }
/// ```
pub struct GifDecoder<T: ZByteReaderTrait> {
    stream: ZReader<T>,
    options: DecoderOptions,
    read_headers: bool,
    width: usize,
    height: usize,
    background_index: u8,
    /// Global palette, empty if there is none
    global_palette: Vec<[u8; 3]>,
    // from the scan over the whole file
    num_frames: usize,
    loop_count: Option<u16>,
    needs_alpha: bool,
    // frame state
    /// The frame whose image data comes next in the stream
    frame: Option<FrameInfo>,
    /// RGBA palette of `frame`, the transparent entry has alpha 0
    frame_palette: [[u8; 4]; 256],
    frame_pal_len: usize,
    control: GraphicControl,
    frames_decoded: usize,
    /// The trailer was read or the data ended
    finished: bool,
    /// The last frame drawn, disposed of before the next one is drawn
    previous: Option<FrameInfo>,
    /// The canvas under the previous frame, when it is disposed of by
    /// restoring: `(x0, y0, x1, y1)` and the pixels
    saved_rect: (usize, usize, usize, usize),
    saved: Vec<u8>,
    // scratch space reused across frames
    lzw: Option<LzwDecoder>,
    data: Vec<u8>,
    indices: Vec<u8>,
    /// The canvas for [`decode`](Self::decode)
    canvas: Vec<u8>,
}

impl<T: ZByteReaderTrait> GifDecoder<T> {
    /// Create a decoder with default options
    pub fn new(source: T) -> GifDecoder<T> {
        GifDecoder::new_with_options(source, DecoderOptions::default())
    }

    /// Create a decoder with the given options.
    ///
    /// The options set limits on the width and height, and strict mode: in
    /// strict mode truncated data and invalid codes are errors, otherwise what
    /// could be decoded is kept, as browsers do.
    pub fn new_with_options(source: T, options: DecoderOptions) -> GifDecoder<T> {
        GifDecoder {
            stream: ZReader::new(source),
            options,
            read_headers: false,
            width: 0,
            height: 0,
            background_index: 0,
            global_palette: Vec::new(),
            num_frames: 0,
            loop_count: None,
            needs_alpha: false,
            frame: None,
            frame_palette: [[0, 0, 0, 255]; 256],
            frame_pal_len: 0,
            control: GraphicControl::default(),
            frames_decoded: 0,
            finished: false,
            previous: None,
            saved_rect: (0, 0, 0, 0),
            saved: Vec::new(),
            lzw: None,
            data: Vec::new(),
            indices: Vec::new(),
            canvas: Vec::new(),
        }
    }

    /// The options the decoder uses
    pub const fn options(&self) -> &DecoderOptions {
        &self.options
    }

    /// Change the options the decoder uses
    pub fn set_options(&mut self, options: DecoderOptions) {
        self.options = options;
    }

    /// Read the header, and then everything up to the next frame's image data,
    /// so that [`frame_info`](Self::frame_info) describes the next frame.
    ///
    /// Calling it again before the frame is decoded does nothing, so it is
    /// safe to call at the start of every iteration of a frame loop.
    pub fn decode_headers(&mut self) -> Result<(), GifDecoderErrors> {
        if !self.read_headers {
            self.read_header()?;
            self.read_headers = true;
        }
        if self.frame.is_none() && !self.finished {
            self.read_to_next_frame()?;
        }
        Ok(())
    }

    fn read_header(&mut self) -> Result<(), GifDecoderErrors> {
        let magic = self
            .stream
            .read_fixed_bytes_or_error::<6>()
            .map_err(|_| GifDecoderErrors::NotAGif)?;
        if &magic != GIF87A_SIGNATURE && &magic != GIF89A_SIGNATURE {
            return Err(GifDecoderErrors::NotAGif);
        }
        self.width = usize::from(self.stream.get_u16_le_err()?);
        self.height = usize::from(self.stream.get_u16_le_err()?);
        // global color table flag, color resolution, sort flag, table size
        let flags = self.stream.read_u8_err()?;
        self.background_index = self.stream.read_u8_err()?;
        // pixel aspect ratio, ignored
        let _ = self.stream.read_u8_err()?;

        if self.width == 0 || self.height == 0 {
            return Err(GifDecoderErrors::ZeroDimensions);
        }
        self.check_dimensions(self.width, self.height)?;

        if flags & COLOR_TABLE_FLAG != 0 {
            self.global_palette = self.read_palette(color_table_entries(flags))?;
        }
        trace!("Image width: {}", self.width);
        trace!("Image height: {}", self.height);

        self.scan()?;

        trace!("Frames: {}", self.num_frames);
        trace!("Loop count: {:?}", self.loop_count);
        trace!("Colorspace: {:?}", self.colorspace());
        Ok(())
    }

    fn check_dimensions(&self, width: usize, height: usize) -> Result<(), GifDecoderErrors> {
        if width > self.options.max_width() {
            return Err(GifDecoderErrors::TooLargeDimensions(
                "width",
                self.options.max_width(),
                width,
            ));
        }
        if height > self.options.max_height() {
            return Err(GifDecoderErrors::TooLargeDimensions(
                "height",
                self.options.max_height(),
                height,
            ));
        }
        Ok(())
    }

    fn read_palette(&mut self, entries: usize) -> Result<Vec<[u8; 3]>, GifDecoderErrors> {
        let mut bytes = vec![0_u8; entries * 3];
        self.stream.read_exact_bytes(&mut bytes)?;
        Ok(bytes.chunks_exact(3).map(|c| [c[0], c[1], c[2]]).collect())
    }

    fn skip_sub_blocks(&mut self) -> Result<(), GifDecoderErrors> {
        loop {
            let len = self.stream.read_u8_err()?;
            if len == BLOCK_TERMINATOR {
                return Ok(());
            }
            self.stream.skip(usize::from(len))?;
        }
    }

    /// Walk over the rest of the file without decoding image data, to count
    /// the frames, find the loop count and see whether any pixel can be
    /// transparent. Skipping data blocks is cheap, and knowing the frame count
    /// up front means callers can allocate once.
    fn scan(&mut self) -> Result<(), GifDecoderErrors> {
        let start = self.stream.position()?;
        let _ = self.scan_inner();
        self.stream.set_position(start as usize)?;
        Ok(())
    }

    /// A pixel can only end up transparent if the first frame leaves it so
    /// (it has a transparent color, does not cover the canvas, or is restored
    /// away), or a frame is cleared to the background. Once the canvas is
    /// opaque, transparent colors in later frames just leave it as it is.
    fn scan_inner(&mut self) -> Result<(), GifDecoderErrors> {
        let mut disposal = DisposalMethod::Unspecified;
        let mut transparent = false;
        loop {
            match self.stream.read_u8_err()? {
                EXTENSION_INTRODUCER => match self.stream.read_u8_err()? {
                    GRAPHIC_CONTROL_LABEL => {
                        let len = self.stream.read_u8_err()?;
                        let mut block = [0_u8; 255];
                        self.stream
                            .read_exact_bytes(&mut block[..usize::from(len)])?;
                        if len >= GRAPHIC_CONTROL_BLOCK_SIZE {
                            let packed = block[0];
                            disposal = DisposalMethod::from_u8(disposal_bits(packed));
                            transparent = packed & TRANSPARENT_COLOR_FLAG != 0;
                            if disposal == DisposalMethod::Background {
                                self.needs_alpha = true;
                            }
                        }
                        self.skip_sub_blocks()?;
                    }
                    APPLICATION_LABEL => {
                        let len = self.stream.read_u8_err()?;
                        let mut block = [0_u8; 255];
                        self.stream
                            .read_exact_bytes(&mut block[..usize::from(len)])?;
                        let identifier = &block[..usize::from(APPLICATION_BLOCK_SIZE)];
                        let looping = len == APPLICATION_BLOCK_SIZE
                            && (identifier == NETSCAPE_APPLICATION
                                || identifier == ANIMEXTS_APPLICATION);
                        loop {
                            let len = self.stream.read_u8_err()?;
                            if len == BLOCK_TERMINATOR {
                                break;
                            }
                            self.stream
                                .read_exact_bytes(&mut block[..usize::from(len)])?;
                            if looping
                                && len >= LOOP_SUB_BLOCK_SIZE
                                && block[0] == LOOP_SUB_BLOCK_ID
                            {
                                self.loop_count = Some(u16::from_le_bytes([block[1], block[2]]));
                            }
                        }
                    }
                    _ => self.skip_sub_blocks()?,
                },
                IMAGE_SEPARATOR => {
                    let d = self
                        .stream
                        .read_fixed_bytes_or_error::<IMAGE_DESCRIPTOR_SIZE>()?;
                    let left = usize::from(u16::from_le_bytes([d[0], d[1]]));
                    let top = usize::from(u16::from_le_bytes([d[2], d[3]]));
                    let width = usize::from(u16::from_le_bytes([d[4], d[5]]));
                    let height = usize::from(u16::from_le_bytes([d[6], d[7]]));
                    let flags = d[8];
                    if self.num_frames == 0 {
                        // pixels the first frame does not cover stay transparent,
                        // and restoring after the first frame makes it transparent
                        let covers = left == 0
                            && top == 0
                            && left + width >= self.width
                            && top + height >= self.height;
                        if !covers || disposal == DisposalMethod::Previous || transparent {
                            self.needs_alpha = true;
                        }
                    }
                    disposal = DisposalMethod::Unspecified;
                    transparent = false;
                    if flags & COLOR_TABLE_FLAG != 0 {
                        self.stream.skip(3 * color_table_entries(flags))?;
                    }
                    // LZW minimum code size
                    self.stream.skip(1)?;
                    self.num_frames += 1;
                    self.skip_sub_blocks()?;
                }
                TRAILER => return Ok(()),
                // padding some encoders leave between blocks
                BLOCK_TERMINATOR => {}
                _ => return Ok(()),
            }
        }
    }

    /// Read blocks up to the next image descriptor or the trailer.
    ///
    /// Outside strict mode, data that ends in the middle of a block ends the
    /// image after the frames before it.
    fn read_to_next_frame(&mut self) -> Result<(), GifDecoderErrors> {
        match self.read_to_next_frame_inner() {
            Err(GifDecoderErrors::IoErrors(_)) if !self.options.strict_mode() => {
                warn!("GIF data ends in the middle of a block");
                self.finished = true;
                self.frame = None;
                Ok(())
            }
            result => result,
        }
    }

    fn read_to_next_frame_inner(&mut self) -> Result<(), GifDecoderErrors> {
        let strict = self.options.strict_mode();
        loop {
            let block = match self.stream.read_u8_err() {
                Ok(b) => b,
                Err(e) => {
                    self.finished = true;
                    if strict {
                        return Err(e.into());
                    }
                    warn!("GIF ends without a trailer");
                    return Ok(());
                }
            };
            match block {
                EXTENSION_INTRODUCER => {
                    let label = self.stream.read_u8_err()?;
                    if label == GRAPHIC_CONTROL_LABEL {
                        let len = self.stream.read_u8_err()?;
                        let mut block = [0_u8; 255];
                        self.stream
                            .read_exact_bytes(&mut block[..usize::from(len)])?;
                        if len >= GRAPHIC_CONTROL_BLOCK_SIZE {
                            let packed = block[0];
                            self.control = GraphicControl {
                                disposal: DisposalMethod::from_u8(disposal_bits(packed)),
                                transparent: (packed & TRANSPARENT_COLOR_FLAG != 0)
                                    .then_some(block[3]),
                                delay: u16::from_le_bytes([block[1], block[2]]),
                            };
                        }
                    }
                    // the rest of this extension, or all of any other
                    self.skip_sub_blocks()?;
                }
                IMAGE_SEPARATOR => {
                    self.read_image_descriptor()?;
                    return Ok(());
                }
                TRAILER => {
                    self.finished = true;
                    return Ok(());
                }
                BLOCK_TERMINATOR if !strict => {}
                _ => {
                    self.finished = true;
                    if strict {
                        return Err(GifDecoderErrors::Static("Unknown block in GIF"));
                    }
                    warn!("Unknown block {block:#x}, ignoring the rest of the GIF");
                    return Ok(());
                }
            }
        }
    }

    fn read_image_descriptor(&mut self) -> Result<(), GifDecoderErrors> {
        let d = self
            .stream
            .read_fixed_bytes_or_error::<IMAGE_DESCRIPTOR_SIZE>()?;
        let flags = d[8];
        let control = core::mem::take(&mut self.control);
        let info = FrameInfo {
            left: usize::from(u16::from_le_bytes([d[0], d[1]])),
            top: usize::from(u16::from_le_bytes([d[2], d[3]])),
            width: usize::from(u16::from_le_bytes([d[4], d[5]])),
            height: usize::from(u16::from_le_bytes([d[6], d[7]])),
            delay: control.delay,
            disposal: control.disposal,
            transparent_index: control.transparent,
            interlaced: flags & INTERLACE_FLAG != 0,
            has_local_palette: flags & COLOR_TABLE_FLAG != 0,
        };
        self.check_dimensions(info.width, info.height)?;

        self.frame_palette = [[0, 0, 0, 255]; 256];
        if info.has_local_palette {
            let palette = self.read_palette(color_table_entries(flags))?;
            self.set_frame_palette(&palette);
        } else if !self.global_palette.is_empty() {
            let palette = core::mem::take(&mut self.global_palette);
            self.set_frame_palette(&palette);
            self.global_palette = palette;
        } else {
            return Err(GifDecoderErrors::MissingPalette);
        }
        if let Some(t) = info.transparent_index {
            self.frame_palette[usize::from(t)][3] = 0;
        }
        self.frame = Some(info);
        Ok(())
    }

    fn set_frame_palette(&mut self, palette: &[[u8; 3]]) {
        for (dst, src) in self.frame_palette.iter_mut().zip(palette) {
            *dst = [src[0], src[1], src[2], 255];
        }
        self.frame_pal_len = palette.len();
    }

    /// Width and height of the canvas, after [`decode_headers`](Self::decode_headers)
    pub fn dimensions(&self) -> Option<(usize, usize)> {
        self.read_headers.then_some((self.width, self.height))
    }

    /// The colorspace of decoded canvases: RGBA if any pixel can be
    /// transparent, RGB otherwise.
    ///
    /// Decided from the whole file when the headers are read, so every frame
    /// has the same colorspace.
    pub fn colorspace(&self) -> ColorSpace {
        if self.needs_alpha {
            ColorSpace::RGBA
        } else {
            ColorSpace::RGB
        }
    }

    /// The number of bytes of a canvas, for [`decode_into`](Self::decode_into)
    pub fn output_buffer_size(&self) -> Option<usize> {
        if !self.read_headers {
            return None;
        }
        self.width
            .checked_mul(self.height)?
            .checked_mul(self.colorspace().num_components())
    }

    /// The number of frames, counted when the headers are read
    pub fn num_frames(&self) -> usize {
        self.num_frames
    }

    /// Whether the GIF has more than one frame
    pub fn is_animated(&self) -> bool {
        self.num_frames > 1
    }

    /// The loop count of the `NETSCAPE2.0` application extension, as stored:
    /// 0 loops forever, `n` repeats the animation `n` times after the first
    /// play. `None` if the extension is not present.
    pub fn loop_count(&self) -> Option<u16> {
        self.loop_count
    }

    /// How many times the animation plays in total, 0 meaning forever. `None`
    /// if the GIF is not animated.
    ///
    /// Without a `NETSCAPE2.0` extension an animation plays once; with a loop
    /// count of `n` it plays `n + 1` times, as browsers play it.
    pub fn num_plays(&self) -> Option<u32> {
        if !self.is_animated() {
            return None;
        }
        Some(match self.loop_count {
            None => 1,
            Some(0) => 0,
            Some(n) => u32::from(n) + 1,
        })
    }

    /// The palette index of the background color in the global palette.
    ///
    /// Decoded canvases start transparent and frames disposed of to the
    /// background are cleared to transparent, as browsers do, so this is only
    /// informational.
    pub fn background_index(&self) -> u8 {
        self.background_index
    }

    /// The global palette, empty if there is none
    pub fn global_palette(&self) -> &[[u8; 3]] {
        &self.global_palette
    }

    /// Whether there are frames left to decode
    pub fn more_frames(&self) -> bool {
        self.read_headers
            && (self.frame.is_some() || (!self.finished && self.frames_decoded < self.num_frames))
    }

    /// Information about the next frame, after
    /// [`decode_headers`](Self::decode_headers); `None` if there are no frames
    /// left
    pub fn frame_info(&self) -> Option<FrameInfo> {
        self.frame
    }

    /// The palette of the next frame, as RGBA: the transparent entry, if any,
    /// has an alpha of 0 and every other entry 255. Entries past the end of
    /// the file's palette are opaque black.
    pub fn frame_palette(&self) -> &[[u8; 4]] {
        &self.frame_palette[..self.frame_pal_len.max(1)]
    }

    /// Decode the next frame's LZW data into `self.indices`, in the order
    /// stored. Returns how many indices were decoded.
    ///
    /// With `full` every row is decoded, otherwise decoding stops after the
    /// last row that lands on the canvas.
    fn decode_frame_data(
        &mut self, info: &FrameInfo, full: bool,
    ) -> Result<usize, GifDecoderErrors> {
        let strict = self.options.strict_mode();
        self.frame = None;
        self.frames_decoded += 1;

        let min_code_size = match self.stream.read_u8_err() {
            Ok(v) => v,
            Err(_) => {
                self.finished = true;
                return if strict { Err(GifDecoderErrors::Truncated) } else { Ok(0) };
            }
        };
        let valid = if strict {
            MIN_LZW_CODE_SIZE..=MAX_LZW_CODE_SIZE
        } else {
            1..=MAX_LENIENT_LZW_CODE_SIZE
        };
        if !valid.contains(&min_code_size) {
            self.finished = true;
            return Err(GifDecoderErrors::InvalidCodeSize(min_code_size));
        }

        // gather the data sub-blocks into one buffer
        self.data.clear();
        let mut truncated = false;
        loop {
            let len = match self.stream.read_u8_err() {
                Ok(BLOCK_TERMINATOR) => break,
                Ok(len) => usize::from(len),
                Err(_) => {
                    truncated = true;
                    break;
                }
            };
            let old = self.data.len();
            self.data.resize(old + len, 0);
            // readers such as files may return fewer bytes than asked before
            // the end, so read until the block is full or the data ends
            let mut filled = 0;
            while filled < len {
                let got = self.stream.read_bytes(&mut self.data[old + filled..])?;
                if got == 0 {
                    break;
                }
                filled += got;
            }
            if filled < len {
                self.data.truncate(old + filled);
                truncated = true;
                break;
            }
        }
        if truncated {
            self.finished = true;
            if strict {
                return Err(GifDecoderErrors::Truncated);
            }
            warn!(
                "GIF data ends in the middle of frame {}",
                self.frames_decoded
            );
        }
        let data_len = self.data.len();
        self.data.extend_from_slice(&[0; 8]);

        let num_pixels = info
            .width
            .checked_mul(info.height)
            .ok_or(GifDecoderErrors::OverflowError("frame size"))?;
        let needed = if full || info.interlaced {
            num_pixels
        } else if info.left >= self.width {
            0
        } else {
            info.width * info.height.min(self.height.saturating_sub(info.top))
        };
        if self.indices.len() < needed + OUTPUT_SLACK {
            self.indices.resize(needed + OUTPUT_SLACK, 0);
        }
        let lzw = self.lzw.get_or_insert_with(LzwDecoder::new);
        let (written, end) = lzw.decode(
            min_code_size,
            &self.data,
            data_len,
            &mut self.indices,
            needed,
        );
        match end {
            LzwEnd::Complete => {}
            LzwEnd::InvalidCode => {
                if strict {
                    return Err(GifDecoderErrors::InvalidCode);
                }
                warn!(
                    "Invalid LZW code in frame {}, keeping what was decoded",
                    self.frames_decoded
                );
            }
            LzwEnd::EndCode | LzwEnd::OutOfData => {
                if strict {
                    return Err(GifDecoderErrors::Truncated);
                }
                if !truncated {
                    warn!(
                        "Frame {} has fewer pixels than its size",
                        self.frames_decoded
                    );
                }
            }
        }
        Ok(written)
    }

    /// Decode the next frame's palette indices, one byte per pixel, row by
    /// row (de-interlaced), for the frame's rectangle only: `width * height`
    /// bytes. Use [`frame_palette`](Self::frame_palette), read before this
    /// call, to turn them into colors.
    ///
    /// Pixels the data does not reach are 0. This does not draw on any
    /// canvas; mixing it with [`decode_into`](Self::decode_into) on one
    /// decoder skips that frame's drawing.
    pub fn decode_indices(&mut self) -> Result<Vec<u8>, GifDecoderErrors> {
        self.decode_headers()?;
        let info = self.frame.ok_or(GifDecoderErrors::NoMoreFrames)?;
        let written = self.decode_frame_data(&info, true)?;
        let num_pixels = info.width * info.height;
        let mut out = vec![0; num_pixels];
        let stored = &self.indices[..written.min(num_pixels)];
        if info.interlaced {
            for (row, src) in stored.chunks(info.width.max(1)).enumerate() {
                let y = interlaced_row(row, info.height);
                out[y * info.width..y * info.width + src.len()].copy_from_slice(src);
            }
        } else {
            out[..stored.len()].copy_from_slice(stored);
        }
        Ok(out)
    }

    /// Decode the next frame and draw it on `canvas`, which must hold what the
    /// previous call left in it (anything for the first frame, which starts
    /// from a transparent canvas). After the call `canvas` is the complete
    /// image for this frame, in [`colorspace`](Self::colorspace).
    ///
    /// `canvas` must be at least [`output_buffer_size`](Self::output_buffer_size)
    /// bytes.
    pub fn decode_into(&mut self, canvas: &mut [u8]) -> Result<(), GifDecoderErrors> {
        self.decode_headers()?;
        let info = self.frame.ok_or(GifDecoderErrors::NoMoreFrames)?;
        let size = self
            .output_buffer_size()
            .ok_or(GifDecoderErrors::OverflowError("canvas size"))?;
        if canvas.len() < size {
            return Err(GifDecoderErrors::TooSmallSize(size, canvas.len()));
        }
        let canvas = &mut canvas[..size];
        let first = self.frames_decoded == 0;
        let written = self.decode_frame_data(&info, false)?;

        let components = self.colorspace().num_components();
        if first {
            canvas.fill(0);
            self.previous = None;
        }
        // dispose of the previous frame
        if let Some(prev) = self.previous.take() {
            match prev.disposal {
                DisposalMethod::Background => {
                    let (x0, y0, x1, y1) = self.clip(&prev);
                    for y in y0..y1 {
                        let row =
                            (y * self.width + x0) * components..(y * self.width + x1) * components;
                        canvas[row].fill(0);
                    }
                }
                DisposalMethod::Previous => {
                    let (x0, y0, x1, y1) = self.saved_rect;
                    let row_len = (x1 - x0) * components;
                    for (y, src) in (y0..y1).zip(self.saved.chunks_exact(row_len.max(1))) {
                        let start = (y * self.width + x0) * components;
                        canvas[start..start + row_len].copy_from_slice(src);
                    }
                }
                DisposalMethod::Keep | DisposalMethod::Unspecified => {}
            }
        }
        // keep what is under this frame if it is to be restored
        if info.disposal == DisposalMethod::Previous {
            let (x0, y0, x1, y1) = self.clip(&info);
            self.saved_rect = (x0, y0, x1, y1);
            self.saved.clear();
            for y in y0..y1 {
                let start = (y * self.width + x0) * components;
                self.saved
                    .extend_from_slice(&canvas[start..start + (x1 - x0) * components]);
            }
        }
        self.draw(canvas, &info, written, components);
        self.previous = Some(info);
        Ok(())
    }

    /// Decode the next frame onto a canvas kept by the decoder and return a
    /// copy of it.
    ///
    /// A convenience over [`decode_into`](Self::decode_into), which avoids
    /// the copy; do not mix the two on one decoder.
    pub fn decode(&mut self) -> Result<Vec<u8>, GifDecoderErrors> {
        self.decode_headers()?;
        let size = self
            .output_buffer_size()
            .ok_or(GifDecoderErrors::OverflowError("canvas size"))?;
        let mut canvas = core::mem::take(&mut self.canvas);
        canvas.resize(size, 0);
        let result = self.decode_into(&mut canvas);
        self.canvas = canvas;
        result.map(|()| self.canvas.clone())
    }

    /// The part of a frame's rectangle that lies on the canvas
    fn clip(&self, info: &FrameInfo) -> (usize, usize, usize, usize) {
        let x0 = info.left.min(self.width);
        let y0 = info.top.min(self.height);
        let x1 = (info.left + info.width).min(self.width);
        let y1 = (info.top + info.height).min(self.height);
        (x0, y0, x1, y1)
    }

    fn draw(&self, canvas: &mut [u8], info: &FrameInfo, written: usize, components: usize) {
        let (x0, _, x1, _) = self.clip(info);
        let visible = x1 - x0;
        if visible == 0 || info.width == 0 {
            return;
        }
        let palette = &self.frame_palette;
        let transparent = info.transparent_index;
        let stored = &self.indices[..written];
        for (row, src) in stored.chunks(info.width).enumerate() {
            let y = if info.interlaced { interlaced_row(row, info.height) } else { row };
            let cy = info.top + y;
            if cy >= self.height {
                if info.interlaced {
                    continue;
                }
                break;
            }
            let src = &src[..src.len().min(visible)];
            let start = (cy * self.width + x0) * components;
            let dst = &mut canvas[start..start + src.len() * components];
            match (components, transparent) {
                (4, None) => {
                    for (d, &i) in dst.chunks_exact_mut(4).zip(src) {
                        d.copy_from_slice(&palette[usize::from(i)]);
                    }
                }
                (4, Some(t)) => {
                    for (d, &i) in dst.chunks_exact_mut(4).zip(src) {
                        if i != t {
                            d.copy_from_slice(&palette[usize::from(i)]);
                        }
                    }
                }
                (_, None) => {
                    for (d, &i) in dst.chunks_exact_mut(3).zip(src) {
                        d.copy_from_slice(&palette[usize::from(i)][..3]);
                    }
                }
                (_, Some(t)) => {
                    for (d, &i) in dst.chunks_exact_mut(3).zip(src) {
                        if i != t {
                            d.copy_from_slice(&palette[usize::from(i)][..3]);
                        }
                    }
                }
            }
        }
    }
}

/// The image row of the `row`th stored row of an interlaced frame `height`
/// rows high: every 8th row from 0, every 8th from 4, every 4th from 2, then
/// every 2nd from 1.
fn interlaced_row(row: usize, height: usize) -> usize {
    let pass1 = height.div_ceil(8);
    if row < pass1 {
        return row * 8;
    }
    let row = row - pass1;
    let pass2 = (height + 3) / 8;
    if row < pass2 {
        return 4 + row * 8;
    }
    let row = row - pass2;
    let pass3 = (height + 1) / 4;
    if row < pass3 {
        return 2 + row * 4;
    }
    1 + (row - pass3) * 2
}

#[cfg(test)]
mod tests {
    use super::interlaced_row;

    #[test]
    fn interlaced_rows_cover_every_row_once() {
        for height in 1..40 {
            let mut seen = alloc::vec![false; height];
            for row in 0..height {
                let y = interlaced_row(row, height);
                assert!(y < height && !seen[y], "height {height} row {row}");
                seen[y] = true;
            }
        }
    }
}
