/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! A GIF decoder and encoder, with animation support.
//!
//! # Decoding
//! [`GifDecoder`] decodes every frame to the complete image, with earlier
//! frames drawn and disposed of as the file says, one frame at a time onto a
//! canvas the caller owns. Memory use does not grow with the number of frames.
//!
//! Read the headers once, then decode frame by frame:
//!
//! ```no_run
//! use zune_core::bytestream::ZCursor;
//! use zune_gif::GifDecoder;
//!
//! let data = std::fs::read("animation.gif").unwrap();
//! let mut decoder = GifDecoder::new(ZCursor::new(&data));
//! decoder.decode_headers().unwrap();
//!
//! let mut canvas = vec![0; decoder.output_buffer_size().unwrap()];
//! while decoder.more_frames() {
//!     decoder.decode_headers().unwrap();
//!     let info = decoder.frame_info().unwrap();
//!     decoder.decode_into(&mut canvas).unwrap();
//!     // canvas is the whole image for this frame, shown for info.delay / 100 s
//! }
//! ```
//!
//! Canvases are RGBA when any pixel can be transparent and RGB otherwise, see
//! [`GifDecoder::colorspace`]. For the palette indices of each frame use
//! [`GifDecoder::decode_indices`] and [`GifDecoder::frame_palette`].
//!
//! Outside strict mode ([`DecoderOptions::set_strict_mode`]) damaged files
//! decode as far as their data goes, as browsers show them.
//!
//! # Encoding
//! [`GifEncoder`] takes whole frames in Luma, LumaA, RGB or RGBA. Frames with
//! 256 colors or fewer are stored exactly, others are reduced to a palette
//! chosen for them. After the first frame only the changed rectangle is
//! stored, with unchanged pixels transparent.
//!
//! # Loop counts
//! [`GifDecoder::num_plays`] and [`GifEncoder::set_animation`] count the total
//! number of plays, 0 meaning forever: an animation without a `NETSCAPE2.0`
//! extension plays once, and one with a loop count of `n` plays `n + 1` times,
//! as browsers play it. [`GifDecoder::loop_count`] gives the value as stored.
//!
//! [`DecoderOptions::set_strict_mode`]: zune_core::options::DecoderOptions::set_strict_mode
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]

extern crate alloc;

pub use zune_core;

pub use crate::decoder::GifDecoder;
pub use crate::encoder::GifEncoder;
pub use crate::enums::{DisposalMethod, FrameInfo};
pub use crate::errors::{GifDecoderErrors, GifEncoderErrors};

mod constants;
mod decoder;
mod encoder;
mod enums;
mod errors;
mod lzw;
mod quantize;
