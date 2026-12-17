/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Values from the GIF89a specification
//! (<https://www.w3.org/Graphics/GIF/spec-gif89a.txt>), named.

/// Signature and version of a GIF87a file
pub(crate) const GIF87A_SIGNATURE: &[u8; 6] = b"GIF87a";
/// Signature and version of a GIF89a file
pub(crate) const GIF89A_SIGNATURE: &[u8; 6] = b"GIF89a";

// Block introducers, the first byte of every block after the header

/// Starts an extension: graphic control, application, comment, plain text
pub(crate) const EXTENSION_INTRODUCER: u8 = 0x21;
/// Starts an image descriptor, which is followed by the image's data
pub(crate) const IMAGE_SEPARATOR: u8 = 0x2C;
/// Ends the file
pub(crate) const TRAILER: u8 = 0x3B;
/// A data sub-block of length zero, which ends a run of sub-blocks. Some
/// encoders also leave stray ones between blocks.
pub(crate) const BLOCK_TERMINATOR: u8 = 0x00;

// Extension labels, the byte after the extension introducer

/// Graphic control extension: delay, disposal and transparent color of the
/// next image
pub(crate) const GRAPHIC_CONTROL_LABEL: u8 = 0xF9;
/// Application extension, such as the `NETSCAPE2.0` loop count
pub(crate) const APPLICATION_LABEL: u8 = 0xFF;

/// Size of a graphic control extension's block: packed fields, delay (2
/// bytes) and transparent color index
pub(crate) const GRAPHIC_CONTROL_BLOCK_SIZE: u8 = 4;
/// Size of an application extension's first block: an 8 byte identifier and
/// a 3 byte authentication code
pub(crate) const APPLICATION_BLOCK_SIZE: u8 = 11;
/// Application identifier and authentication code of the loop count extension
pub(crate) const NETSCAPE_APPLICATION: &[u8; 11] = b"NETSCAPE2.0";
/// An older identifier for the same loop count extension
pub(crate) const ANIMEXTS_APPLICATION: &[u8; 11] = b"ANIMEXTS1.0";
/// Size of the loop count sub-block: its id and the 16 bit count
pub(crate) const LOOP_SUB_BLOCK_SIZE: u8 = 3;
/// Id of the loop count sub-block in the loop count extension
pub(crate) const LOOP_SUB_BLOCK_ID: u8 = 1;

/// Size of an image descriptor after the image separator: left, top, width
/// and height (2 bytes each) and packed fields
pub(crate) const IMAGE_DESCRIPTOR_SIZE: usize = 9;

// Packed fields of the logical screen descriptor and the image descriptor

/// A color table follows: the global table in the logical screen descriptor,
/// the frame's local table in an image descriptor
pub(crate) const COLOR_TABLE_FLAG: u8 = 0x80;
/// The image's rows are stored interlaced (image descriptor)
pub(crate) const INTERLACE_FLAG: u8 = 0x40;
/// A color resolution of 8 bits per primary (logical screen descriptor)
pub(crate) const COLOR_RESOLUTION_8_BITS: u8 = 0x70;
/// The size field of a color table: it holds `2 << size` entries
pub(crate) const COLOR_TABLE_SIZE_MASK: u8 = 0x07;

// Packed fields of the graphic control extension

/// The transparent color index is in use
pub(crate) const TRANSPARENT_COLOR_FLAG: u8 = 0x01;
/// Position of the 3 bit disposal method
pub(crate) const DISPOSAL_SHIFT: u8 = 2;
/// The disposal method's bits, after shifting
pub(crate) const DISPOSAL_MASK: u8 = 0x07;

// LZW minimum code size, the byte before an image's data sub-blocks

/// Smallest LZW minimum code size the spec allows (1 bit images also use 2)
pub(crate) const MIN_LZW_CODE_SIZE: u8 = 2;
/// Largest LZW minimum code size the spec allows, for 8 bit indices
pub(crate) const MAX_LZW_CODE_SIZE: u8 = 8;
/// Largest LZW minimum code size decoded outside strict mode. Codes are at
/// most 12 bits, so 11 is the most that leaves room for the clear and end
/// codes.
pub(crate) const MAX_LENIENT_LZW_CODE_SIZE: u8 = 11;

/// Multiplier for multiplicative hashing: 2^32 divided by the golden ratio
pub(crate) const GOLDEN_RATIO_HASH: u32 = 0x9E37_79B1;

/// Number of entries in the color table that the packed fields describe
#[inline]
pub(crate) const fn color_table_entries(packed: u8) -> usize {
    2 << (packed & COLOR_TABLE_SIZE_MASK)
}

/// The disposal method field of a graphic control extension's packed fields
#[inline]
pub(crate) const fn disposal_bits(packed: u8) -> u8 {
    (packed >> DISPOSAL_SHIFT) & DISPOSAL_MASK
}
