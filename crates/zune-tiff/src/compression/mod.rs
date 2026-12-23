/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! Decompressing strips and tiles

use alloc::boxed::Box;
use alloc::vec::Vec;
use core::ops::Range;

use zune_core::bytestream::ZByteReaderTrait;
use zune_core::log::warn;
use zune_inflate::errors::{DecodeErrorStatus, InflateDecodeErrors};
use zune_inflate::{DecodeStatus, StreamingDecoder};

use crate::enums::Compression;
use crate::errors::TiffDecoderErrors;
use crate::ifd::Container;
use crate::image::Image;

pub(crate) mod fax;
#[cfg(feature = "jpeg")]
pub(crate) mod jpeg;
pub(crate) mod lzw;
pub(crate) mod packbits;

/// Why decompressing a strip or tile stopped
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub(crate) enum Stop {
    /// The output is full
    Full,
    /// The data ended before that
    EndOfData,
    /// The data makes no sense from here on
    Corrupt(&'static str),
}

/// What a strip or tile should decompress to
#[derive(Copy, Clone, Debug)]
#[cfg_attr(not(feature = "jpeg"), allow(dead_code))]
pub(crate) struct ChunkShape {
    /// in pixels
    pub width: usize,
    pub rows: usize,
    /// Number of samples per pixel in the chunk
    pub samples: usize,
    /// Give YCbCr from a JPEG as it is, instead of converting it to RGB
    pub keep_ycbcr: bool,
}

/// Decompressors, reusable across strips and tiles. They are set up when first
/// needed.
#[derive(Default)]
pub(crate) struct Decompressor {
    lzw: Option<lzw::LzwDecoder>,
    fax: Option<fax::FaxDecoder>,
}

impl Decompressor {
    /// Whether images with this compression can be decoded
    pub fn supports(compression: Compression) -> Result<(), TiffDecoderErrors> {
        match compression {
            Compression::None
            | Compression::CcittRle
            | Compression::CcittRleW
            | Compression::Fax3
            | Compression::Fax4
            | Compression::Lzw
            | Compression::Deflate
            | Compression::OldDeflate
            | Compression::PackBits => Ok(()),
            #[cfg(feature = "jpeg")]
            Compression::Jpeg | Compression::OldJpeg => Ok(()),
            c => Err(TiffDecoderErrors::UnsupportedCompression(c)),
        }
    }

    /// Decompress `data`, all of one strip or tile, into `out`.
    ///
    /// Returns how many bytes were written and why decoding stopped, the rest
    /// of `out` is as it was.
    pub fn decompress(
        &mut self, image: &Image, shape: ChunkShape, data: &mut [u8], out: &mut [u8],
    ) -> (usize, Stop) {
        if image.low_bit_first {
            data.iter_mut().for_each(|b| *b = b.reverse_bits());
        }
        match image.info.compression {
            Compression::None => {
                let length = data.len().min(out.len());
                out[..length].copy_from_slice(&data[..length]);
                let stop = if length == out.len() { Stop::Full } else { Stop::EndOfData };
                (length, stop)
            }
            Compression::Lzw => self
                .lzw
                .get_or_insert_with(lzw::LzwDecoder::new)
                .decode(data, out),
            Compression::PackBits => packbits::decode(data, out),
            Compression::Deflate | Compression::OldDeflate => {
                inflate(data, out, image.confirm_checksum)
            }
            Compression::CcittRle
            | Compression::CcittRleW
            | Compression::Fax3
            | Compression::Fax4 => self.fax.get_or_insert_with(fax::FaxDecoder::new).decode(
                image.fax,
                data,
                shape.width,
                out,
            ),
            #[cfg(feature = "jpeg")]
            Compression::Jpeg | Compression::OldJpeg => jpeg::decode(image, shape, data, out),
            _ => (0, Stop::Corrupt("unsupported compression")),
        }
    }
}

fn inflate(data: &[u8], out: &mut [u8], confirm_checksum: bool) -> (usize, Stop) {
    let mut decoder = inflate_decoder(data, confirm_checksum);
    decoder.set_limit(out.len() + DEFLATE_MAX_MATCH);
    let mut status = decoder.decode_chunk(data, true, out);
    let mut written = decoder.current_dest_offset();
    if written < out.len() && matches!(status, DecodeStatus::NeedsMoreOutput { .. }) {
        // the strip has more rows than fit, and one match has bytes of both
        let kept = keep_window(&mut decoder);
        let start = kept.start;
        let mut end = out[kept].to_vec();
        end.resize(out.len() - start + DEFLATE_MAX_MATCH, 0);
        status = decoder.decode_chunk(data, true, &mut end);
        let decoded = decoder.current_dest_offset().min(out.len() - start);
        out[start..start + decoded].copy_from_slice(&end[..decoded]);
        written = start + decoded;
    }
    let stop = match inflate_stop(status) {
        // only data that was decoded to its end is compared
        WRONG_CHECKSUM => WRONG_CHECKSUM,
        _ if written == out.len() => Stop::Full,
        stop => stop,
    };
    (written, stop)
}

/// The stop for Deflate data that does not have the checksum stored after it
const WRONG_CHECKSUM: Stop = Stop::Corrupt("the checksum of deflate data does not match");

/// A decoder for the Deflate data that starts with `data`. zlib data starts
/// with two bytes that are a multiple of 31 and ends with a checksum, which the
/// decoder compares if asked to. Some writers leave both out
fn inflate_decoder(data: &[u8], confirm_checksum: bool) -> StreamingDecoder {
    match data {
        [a, b, ..] if a & 15 == 8 && (usize::from(*a) << 8 | usize::from(*b)) % 31 == 0 => {
            StreamingDecoder::new_zlib(confirm_checksum)
        }
        _ => StreamingDecoder::new(),
    }
}

/// Let `decoder` go on at the start of an output, where the caller moves the
/// window that later matches can copy from. Returns where the window is now
fn keep_window(decoder: &mut StreamingDecoder) -> Range<usize> {
    let end = decoder.current_dest_offset();
    let start = end.saturating_sub(DEFLATE_WINDOW);
    decoder.slide_window(start);
    start..end
}

/// Make `buffer` at least `size` bytes long
fn grow(buffer: &mut Vec<u8>, size: usize) {
    if buffer.len() < size {
        buffer.resize(size, 0);
    }
}

/// Why inflating ended with `status`, before the output was full
fn inflate_stop(status: DecodeStatus) -> Stop {
    match status {
        DecodeStatus::Finished => Stop::EndOfData,
        DecodeStatus::Error(InflateDecodeErrors {
            error: DecodeErrorStatus::MismatchedAdler(..),
            ..
        }) => WRONG_CHECKSUM,
        DecodeStatus::Error(e) => {
            warn!("{e:?}");
            Stop::Corrupt("invalid deflate data")
        }
        _ => Stop::Corrupt("invalid deflate data"),
    }
}

/// How far back a match of Deflate can copy from
const DEFLATE_WINDOW: usize = 1 << 15;
/// The most bytes that a match of Deflate has. A strip can have more rows than
/// are asked for, and the match with the last byte of these can go on for almost
/// as long
const DEFLATE_MAX_MATCH: usize = 258;
/// Bytes that [`StripReader`] holds. What later data can copy is moved to the
/// start each time they are full. For Deflate that is the window, and little
/// work if the bytes are several times its size. For LZW it is the strings of
/// the table, which usually have two or three bytes each and take less.
const DECOMPRESSED_BYTES: usize = 8 * DEFLATE_WINDOW;
/// Bytes that [`StripReader`] reads from the file at a time
const COMPRESSED_BYTES: usize = 1 << 16;
/// Parts of a strip with more bytes than this are decompressed right to where
/// the caller wants them, except for their start and end. A match of Deflate can
/// copy from a window before the part, so as much is decompressed in the buffer
/// of [`StripReader`] and copied out, and the last window of the part is copied
/// back for the next one. In a part of two windows that is all of it.
const COPIED_BYTES: usize = 2 * DEFLATE_WINDOW;

/// Decompresses strips from top to bottom in parts of any size, and reads no
/// more of the file than that needs. Neither the compressed nor the
/// decompressed strip is ever in memory whole, unless it is small or the table
/// of an LZW strip has all of it. The buffers are reused from strip to strip.
#[derive(Default)]
pub(crate) struct StripReader {
    source:  StripSource,
    /// Whether the start of the strip was looked at
    started: bool,
    /// Whether the checksum of Deflate data is compared
    confirm: bool,
    method:  Method,
    /// Decompressed data, up to where the decoder is. Between two parts it has
    /// all that later data can copy
    output:  Vec<u8>,
    /// Where in `output` the strip ends, which can be after what fits. Data that
    /// goes on after it is refused, as when a strip is decompressed whole
    end:     usize,
    /// How much of `output` was given out
    given:   usize,
    /// Why there will be no more
    stop:    Option<Stop>
}

#[derive(Default)]
enum Method {
    #[default]
    Stored,
    Deflate(Box<StreamingDecoder>),
    Lzw(lzw::LzwDecoder)
}

impl StripReader {
    /// Whether strips with this compression can be decompressed in parts
    pub fn supports(compression: Compression) -> bool {
        matches!(
            compression,
            Compression::None | Compression::Deflate | Compression::OldDeflate | Compression::Lzw
        )
    }

    /// Go to the strip of `length` bytes at `offset`. The image must have a
    /// compression that is [supported](Self::supports), and `size` is how many
    /// decompressed bytes will be read
    pub fn start(&mut self, image: &Image, offset: u64, length: u64, size: usize) {
        self.source.start(offset, length, image.low_bit_first);
        self.started = false;
        self.confirm = image.confirm_checksum;
        self.end = size;
        self.given = 0;
        self.stop = None;
        match (image.info.compression, &mut self.method) {
            (Compression::None, method) => {
                *method = Method::Stored;
                return;
            }
            (Compression::Lzw, Method::Lzw(_)) => {}
            (Compression::Lzw, method) => *method = Method::Lzw(lzw::LzwDecoder::new()),
            // the decoder is made when the start of the data is there
            (_, Method::Deflate(_)) => {}
            (_, method) => *method = Method::Deflate(Box::new(StreamingDecoder::new()))
        }
        grow(&mut self.output, DECOMPRESSED_BYTES.min(size + DEFLATE_MAX_MATCH));
    }

    /// Fill `out` with the next bytes of the strip.
    ///
    /// Returns like [`Decompressor::decompress`]
    pub fn read<T: ZByteReaderTrait>(
        &mut self, container: &mut Container<T>, out: &mut [u8]
    ) -> Result<(usize, Stop), TiffDecoderErrors> {
        if matches!(self.method, Method::Stored) {
            let read = self.source.read(container, out)?;
            let stop = if read == out.len() { Stop::Full } else { Stop::EndOfData };
            return Ok((read, stop));
        }
        if !self.started {
            self.started = true;
            self.source.fill(container)?;
            let data = self.source.data();
            match &mut self.method {
                Method::Stored => {}
                Method::Deflate(decoder) => {
                    **decoder = inflate_decoder(data, self.confirm);
                    decoder.set_limit(self.end + DEFLATE_MAX_MATCH);
                }
                Method::Lzw(decoder) => decoder.restart(data)
            }
        }
        let mut written = 0;
        loop {
            let ready = &self.output[self.given..self.position()];
            let length = ready.len().min(out.len() - written);
            out[written..written + length].copy_from_slice(&ready[..length]);
            written += length;
            self.given += length;
            if written == out.len() {
                let stop = self.checksum_stop(container)?;
                return Ok((written, stop.unwrap_or(Stop::Full)));
            }
            if let Some(stop) = self.stop {
                return Ok((written, stop));
            }
            // all that was decompressed is given out
            if self.can_continue_in(written, out.len()) {
                written = self.decompress_into(container, out, written)?;
            } else {
                self.decompress(container, written, out.len())?;
            }
        }
    }

    /// Once all of the strip was given out, read what comes after it for the
    /// checksum of Deflate data. Returns the stop of a checksum that does not
    /// match. As when a strip is decompressed whole, nothing is compared if the
    /// data does not end there.
    fn checksum_stop<T: ZByteReaderTrait>(
        &mut self, container: &mut Container<T>
    ) -> Result<Option<Stop>, TiffDecoderErrors> {
        if self.confirm && self.given == self.end {
            // until the data ended, or went on after the strip
            while self.stop.is_none()
                && matches!(&self.method, Method::Deflate(d) if d.current_dest_offset() <= self.end)
            {
                self.decompress(container, 0, 0)?;
            }
        }
        Ok(self.stop.filter(|stop| *stop == WRONG_CHECKSUM))
    }

    /// Whether a part of `size` bytes is decompressed right to its place where
    /// that is possible, see [`COPIED_BYTES`]. The table of the LZW decoder has
    /// positions of 32 bits
    fn is_direct(size: usize) -> bool {
        size > COPIED_BYTES && size <= u32::MAX as usize
    }

    /// Whether the next data copies nothing from before a part of `size` bytes,
    /// of which `written` are there, and enough of the part is left
    fn can_continue_in(&self, written: usize, size: usize) -> bool {
        let left = size - written;
        Self::is_direct(size)
            && match &self.method {
                Method::Stored => false,
                Method::Deflate(decoder) => {
                    // the second is for the first part of a strip
                    left > DEFLATE_WINDOW
                        && (written >= DEFLATE_WINDOW || decoder.decoded_bytes() == written)
                }
                Method::Lzw(decoder) => {
                    left > lzw::LzwDecoder::MAX_STRING && decoder.is_cleared()
                }
            }
    }

    /// Decompress to `out[written..]` until the next match or string may not
    /// fit, and keep in `output` what later data can copy. Returns how much of
    /// `out` is written then.
    ///
    /// All of `output` must be given out, and
    /// [`can_continue_in`](Self::can_continue_in) must hold.
    fn decompress_into<T: ZByteReaderTrait>(
        &mut self, container: &mut Container<T>, out: &mut [u8], written: usize
    ) -> Result<usize, TiffDecoderErrors> {
        let (end, kept, room) = match &mut self.method {
            Method::Stored => unreachable!("strips without compression are read as they are"),
            Method::Deflate(decoder) => {
                // never negative: `output` still has the `written` bytes, or the
                // window that was kept when it was full and what came after that
                let moved = decoder.current_dest_offset() - written;
                decoder.slide_window(moved);
                let status = self.source.inflate(container, decoder, out)?;
                if !matches!(status, DecodeStatus::NeedsMoreOutput { .. }) {
                    self.stop = Some(inflate_stop(status));
                }
                let end = decoder.current_dest_offset();
                (end, keep_window(decoder), DEFLATE_MAX_MATCH)
            }
            Method::Lzw(decoder) => {
                decoder.move_to(written);
                let until = out.len() - lzw::LzwDecoder::MAX_STRING;
                let stop = self.source.decode_lzw(container, decoder, out, until, false)?;
                self.stop = Some(stop).filter(|stop| *stop != Stop::Full);
                let end = decoder.position();
                let strings = decoder.move_strings();
                let room = strings.len() + lzw::LzwDecoder::MAX_STRING;
                (end, strings, room)
            }
        };
        let left = self.end - self.given - (end - written);
        let length = kept.len();
        grow(&mut self.output, length + room);
        self.output[..length].copy_from_slice(&out[kept]);
        self.given = length;
        self.end = length + left;
        Ok(end)
    }

    /// Where the decoder is in `output`
    fn position(&self) -> usize {
        match &self.method {
            Method::Stored => 0,
            // the last match or string can go on after the end
            Method::Deflate(decoder) => decoder.current_dest_offset().min(self.end),
            Method::Lzw(decoder) => decoder.position().min(self.end)
        }
    }

    /// Decompress more data to `output`, or get the input or the room that this
    /// needs. It is for a part of `size` bytes, of which `written` are there.
    ///
    /// For a part that is [direct](Self::is_direct) that is only what can't go
    /// right to its place. Other parts are taken from as much as fits.
    fn decompress<T: ZByteReaderTrait>(
        &mut self, container: &mut Container<T>, written: usize, size: usize
    ) -> Result<(), TiffDecoderErrors> {
        let is_direct = Self::is_direct(size);
        match &mut self.method {
            Method::Stored => unreachable!("strips without compression are read as they are"),
            Method::Deflate(decoder) => {
                let most = self.end + DEFLATE_MAX_MATCH;
                let mut room = self.output.len().min(most);
                if is_direct {
                    // up to the window, or the end of the part if that is after it
                    let until = if written < DEFLATE_WINDOW { DEFLATE_WINDOW } else { size };
                    room = room.min(self.given + (until - written) + DEFLATE_MAX_MATCH);
                }
                let output = &mut self.output[..room];
                match self.source.inflate(container, decoder, output)? {
                    DecodeStatus::NeedsMoreOutput { .. }
                        if decoder.current_dest_offset() > self.given =>
                    {
                        // these are given out first
                    }
                    DecodeStatus::NeedsMoreOutput { at_least } if room < most => {
                        let window = keep_window(decoder);
                        self.make_room(window, at_least);
                    }
                    status => self.stop = Some(inflate_stop(status))
                }
            }
            Method::Lzw(decoder) => {
                let room = self.output.len().min(self.end);
                let mut until = if room == self.end {
                    room
                } else {
                    room - lzw::LzwDecoder::MAX_STRING
                };
                let mut pause = false;
                if is_direct {
                    let left = size - written;
                    until = until.min(self.given + left);
                    // the rest can go right to its place after a clear code
                    pause = left > lzw::LzwDecoder::MAX_STRING;
                }
                let output = &mut self.output[..room];
                match self.source.decode_lzw(container, decoder, output, until, pause)? {
                    Stop::Full if decoder.position() > self.given => {
                        // these are given out first
                    }
                    Stop::Full if pause && decoder.is_cleared() => {
                        // `decompress_into` goes on
                    }
                    Stop::Full if room < self.end => {
                        let strings = decoder.move_strings();
                        // as much new data as is moved, so that moving takes no
                        // longer than decompressing
                        let room = strings.len() + lzw::LzwDecoder::MAX_STRING;
                        self.make_room(strings, room);
                    }
                    stop => self.stop = Some(stop)
                }
            }
        }
        Ok(())
    }

    /// Drop what was given out, which is everything, except for `kept`, so that
    /// at least `room` more bytes fit
    fn make_room(&mut self, kept: Range<usize>, room: usize) {
        let length = kept.len();
        self.output.copy_within(kept, 0);
        self.end -= self.given - length;
        self.given = length;
        grow(&mut self.output, length + room);
    }
}

/// The part of a strip that was not decompressed yet
#[derive(Default)]
struct StripSource {
    /// Where the rest is in the file
    offset:        u64,
    left:          u64,
    low_bit_first: bool,
    /// Data from the file
    input:         Vec<u8>,
    /// Bytes at the start of the data that are not for the decoder
    used:          usize,
    /// The reader is at `offset`, so the next bytes are read without a seek.
    /// Readers with a buffer drop it when they seek
    positioned:    bool
}

impl StripSource {
    fn start(&mut self, offset: u64, length: u64, low_bit_first: bool) {
        self.offset = offset;
        self.left = length;
        self.low_bit_first = low_bit_first;
        self.input.clear();
        self.used = 0;
        self.positioned = false;
    }

    /// Inflate to `out` until that takes more than the next bytes of the strip
    fn inflate<T: ZByteReaderTrait>(
        &mut self, container: &mut Container<T>, decoder: &mut StreamingDecoder, out: &mut [u8]
    ) -> Result<DecodeStatus, TiffDecoderErrors> {
        loop {
            let is_last = self.left == 0;
            let input = self.data();
            match decoder.decode_chunk(input, is_last, out) {
                DecodeStatus::NeedsMoreInput if !is_last => self.fill(container)?,
                status => return Ok(status)
            }
        }
    }

    /// [`decode_part`](lzw::LzwDecoder::decode_part) of the next bytes of the
    /// strip, until it stops. That is with [`Stop::EndOfData`] where the strip
    /// has no more bytes
    fn decode_lzw<T: ZByteReaderTrait>(
        &mut self, container: &mut Container<T>, decoder: &mut lzw::LzwDecoder, out: &mut [u8],
        until: usize, pause_at_clear: bool
    ) -> Result<Stop, TiffDecoderErrors> {
        loop {
            let is_last = self.left == 0;
            let input = self.data();
            match decoder.decode_part(input, out, until, pause_at_clear) {
                Some(stop) => return Ok(stop),
                None if is_last => return Ok(Stop::EndOfData),
                None => {
                    self.fill(container)?;
                    decoder.next_data();
                }
            }
        }
    }

    /// What the decoder works on
    fn data(&self) -> &[u8] {
        &self.input[self.used..]
    }

    /// Replace `input` with the next bytes
    fn fill<T: ZByteReaderTrait>(
        &mut self, container: &mut Container<T>
    ) -> Result<(), TiffDecoderErrors> {
        let left = usize::try_from(self.left).unwrap_or(usize::MAX);
        let mut input = core::mem::take(&mut self.input);
        input.resize(COMPRESSED_BYTES.min(left), 0);
        let read = self.read(container, &mut input)?;
        input.truncate(read);
        self.input = input;
        self.used = 0;
        Ok(())
    }

    /// Read the next bytes into `out`, fewer than its size only at the end
    fn read<T: ZByteReaderTrait>(
        &mut self, container: &mut Container<T>, out: &mut [u8]
    ) -> Result<usize, TiffDecoderErrors> {
        let length = usize::try_from(self.left)
            .unwrap_or(usize::MAX)
            .min(out.len());
        let read = if self.positioned {
            container.read_next(&mut out[..length])?
        } else {
            container.read_into(self.offset, &mut out[..length])?
        };
        self.positioned = true;
        self.offset += read as u64;
        // the file can end before the strip should
        self.left = if read < length { 0 } else { self.left - read as u64 };
        if self.low_bit_first {
            out[..read].iter_mut().for_each(|b| *b = b.reverse_bits());
        }
        Ok(read)
    }
}

