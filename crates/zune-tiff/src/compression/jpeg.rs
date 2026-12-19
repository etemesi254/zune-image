/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! JPEG strips and tiles, decoded with zune-jpeg.
//!
//! Each one is a JPEG of its own. Tables that all of them share are stored
//! once, in a tag.
//!
//! TIFF 6.0 described another way to store JPEGs, with the parts of the
//! headers spread over tags. Files like that are given a regular header here.

use alloc::vec::Vec;

use zune_core::bytestream::{ZByteReaderTrait, ZCursor};
use zune_core::colorspace::ColorSpace;
use zune_core::log::warn;
use zune_core::options::DecoderOptions;
use zune_jpeg::errors::DecodeErrors;
use zune_jpeg::JpegDecoder;

use super::{ChunkShape, Stop};
use crate::enums::{Compression, Photometric};
use crate::errors::TiffDecoderErrors;
use crate::ifd::Container;
use crate::image::{Image, OldJpeg};

const START_OF_IMAGE: [u8; 2] = [0xFF, 0xD8];
const END_OF_IMAGE: [u8; 2] = [0xFF, 0xD9];
/// Entries of a quantization table
const QUANTIZATION_SIZE: u64 = 64;
/// A Huffman table starts with the number of codes of each length
const HUFFMAN_LENGTHS: u64 = 16;

/// Decode a JPEG strip or tile into `out`
pub(crate) fn decode(
    image: &Image, shape: ChunkShape, data: &[u8], out: &mut [u8],
) -> (usize, Stop) {
    if data.is_empty() {
        return (0, Stop::EndOfData);
    }
    let mut stream = Vec::with_capacity(image.jpeg_tables.len() + data.len() + 64);
    if let Some(tables) = image.jpeg_tables.strip_prefix(&START_OF_IMAGE) {
        stream.extend_from_slice(&START_OF_IMAGE);
        stream.extend_from_slice(tables.strip_suffix(&END_OF_IMAGE).unwrap_or(tables));
        match data.strip_prefix(&START_OF_IMAGE) {
            Some(rest) => stream.extend_from_slice(rest),
            None => {
                // only the old kind has bare scans
                if image.info.compression == Compression::OldJpeg {
                    write_frame(image, shape, &mut stream);
                }
                stream.extend_from_slice(data);
            }
        }
    } else {
        stream.extend_from_slice(data);
    }

    let options = DecoderOptions::default()
        .set_max_width(usize::from(u16::MAX))
        .set_max_height(usize::from(u16::MAX));
    match decode_stream(&stream, options, image, shape, out) {
        Ok(written) if written == out.len() => (written, Stop::Full),
        Ok(written) => (written, Stop::EndOfData),
        Err(e) => {
            warn!("JPEG in TIFF: {e:?}");
            (0, Stop::Corrupt("invalid or unsupported JPEG data"))
        }
    }
}

fn decode_stream(
    stream: &[u8], options: DecoderOptions, image: &Image, shape: ChunkShape, out: &mut [u8],
) -> Result<usize, DecodeErrors> {
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(stream), options);
    decoder.decode_headers()?;
    let input = decoder.input_colorspace().unwrap_or(ColorSpace::Unknown);
    if input.num_components() != shape.samples {
        return Err(DecodeErrors::FormatStatic(
            "The JPEG has another number of components than the image",
        ));
    }
    // The photometric interpretation says what the components are. Asking for
    // the colorspace the JPEG seems to have gives them unchanged
    let convert = image.info.photometric == Photometric::YCbCr && !shape.keep_ycbcr;
    let output = if convert && input == ColorSpace::YCbCr { ColorSpace::RGB } else { input };
    decoder.set_options(options.jpeg_set_out_colorspace(output));

    let (width, height) = decoder
        .dimensions()
        .ok_or(DecodeErrors::FormatStatic("The JPEG has no dimensions"))?;
    if (width, height) == (shape.width, shape.rows) {
        decoder.decode_into(out)?;
        return Ok(out.len());
    }
    // The last strip can have more rows than needed, and some writers cut
    // tiles at the edge of the image
    let pixels = decoder.decode()?;
    let row = shape.width * shape.samples;
    for (o, p) in out
        .chunks_exact_mut(row)
        .zip(pixels.chunks_exact((width * shape.samples).max(1)))
    {
        let length = row.min(p.len());
        o[..length].copy_from_slice(&p[..length]);
    }
    Ok(row * height.min(shape.rows))
}

/// Write the start of frame and start of scan segments
fn write_frame(image: &Image, shape: ChunkShape, out: &mut Vec<u8>) {
    let samples = shape.samples as u8;
    let length = 8 + 3 * u16::from(samples);
    // baseline DCT, 8 bits
    out.extend_from_slice(&[0xFF, 0xC0]);
    out.extend_from_slice(&length.to_be_bytes());
    out.push(8);
    out.extend_from_slice(&(shape.rows as u16).to_be_bytes());
    out.extend_from_slice(&(shape.width as u16).to_be_bytes());
    out.push(samples);
    let (h, v) = image.old_jpeg.as_ref().map_or((1, 1), |j| j.subsampling);
    for i in 0..samples {
        let sampling = if i == 0 { h << 4 | v } else { 0x11 };
        out.extend_from_slice(&[i + 1, sampling, i]);
    }
    let length = 6 + 2 * u16::from(samples);
    out.extend_from_slice(&[0xFF, 0xDA]);
    out.extend_from_slice(&length.to_be_bytes());
    out.push(samples);
    for i in 0..samples {
        out.extend_from_slice(&[i + 1, i << 4 | i]);
    }
    out.extend_from_slice(&[0, 63, 0]);
}

/// Read the tables that old JPEGs keep in tags, as the segments a JPEG has
/// them in
pub(crate) fn old_tables<T: ZByteReaderTrait>(
    container: &mut Container<T>, old: &OldJpeg,
) -> Result<Vec<u8>, TiffDecoderErrors> {
    let mut out = START_OF_IMAGE.to_vec();
    let mut table = Vec::new();
    for (i, &offset) in old.quantization.iter().take(4).enumerate() {
        container.read_at(offset, QUANTIZATION_SIZE, &mut table)?;
        if table.len() as u64 != QUANTIZATION_SIZE {
            return Err(TiffDecoderErrors::Truncated);
        }
        out.extend_from_slice(&[0xFF, 0xDB, 0, 67, i as u8]);
        out.extend_from_slice(&table);
    }
    for (class, offsets) in [(0, &old.dc), (1, &old.ac)] {
        for (i, &offset) in offsets.iter().take(4).enumerate() {
            container.read_at(offset, HUFFMAN_LENGTHS, &mut table)?;
            let codes: u64 = table.iter().map(|&v| u64::from(v)).sum();
            container.read_at(offset, HUFFMAN_LENGTHS + codes, &mut table)?;
            if codes > 256 || table.len() as u64 != HUFFMAN_LENGTHS + codes {
                return Err(TiffDecoderErrors::Truncated);
            }
            out.extend_from_slice(&[0xFF, 0xC4]);
            out.extend_from_slice(&(3 + table.len() as u16).to_be_bytes());
            out.push(class << 4 | i as u8);
            out.extend_from_slice(&table);
        }
    }
    if old.restart_interval != 0 {
        out.extend_from_slice(&[0xFF, 0xDD, 0, 4]);
        out.extend_from_slice(&old.restart_interval.to_be_bytes());
    }
    Ok(out)
}
