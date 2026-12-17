/*
 * Copyright (c) 2023.
 *
 * This software is free software; You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! A fast deflate, zlib and gzip compressor and decompressor in safe Rust.
//!
//! Both are based on Eric Biggers' [libdeflate] and have similar speed and
//! compression. The crate has no `unsafe` code and works without the standard
//! library.
//!
//! The crate has two decoders and an encoder:
//!
//! - [`DeflateDecoder`] decompresses a whole buffer at once: raw deflate, zlib or
//!   gzip. Use it when you have all the compressed data in memory.
//! - [`StreamingDecoder`] decompresses raw deflate data that arrives in pieces, for
//!   example from a network stream or a PNG image's `IDAT` chunks.
//! - [`DeflateEncoder`] compresses a whole buffer to raw deflate, zlib or gzip, at
//!   levels 0 (store) to 9.
//!
//! # Decompressing a whole buffer
//!
//! Pick the method for your format:
//! [`decode_deflate`](DeflateDecoder::decode_deflate),
//! [`decode_zlib`](DeflateDecoder::decode_zlib) or
//! [`decode_gzip`](DeflateDecoder::decode_gzip).
//!
//! ```
//! use zune_inflate::DeflateDecoder;
//!
//! # let compressed = zune_inflate::DeflateEncoder::new(b"hello hello hello").encode_zlib();
//! // `compressed` is zlib data, e.g. read from a file
//! let mut decoder = DeflateDecoder::new(&compressed);
//! let decompressed = decoder.decode_zlib().unwrap();
//! # assert_eq!(decompressed, b"hello hello hello");
//! ```
//!
//! [`DeflateOptions`] change how the decoder works, for example to limit the
//! output size of untrusted input, or to skip checksum verification:
//!
//! ```
//! use zune_inflate::{DeflateDecoder, DeflateOptions};
//!
//! # let compressed = zune_inflate::DeflateEncoder::new(b"hello hello hello").encode_zlib();
//! let options = DeflateOptions::default()
//!     // fail instead of producing more than 10 MiB
//!     .set_limit(10 << 20)
//!     // don't verify the Adler-32 checksum
//!     .set_confirm_checksum(false);
//! let mut decoder = DeflateDecoder::new_with_options(&compressed, options);
//! let decompressed = decoder.decode_zlib().unwrap();
//! # assert_eq!(decompressed, b"hello hello hello");
//! ```
//!
//! # Decompressing a stream
//!
//! [`StreamingDecoder`] takes the compressed data one chunk at a time and writes to
//! an output buffer that you own and grow. See its documentation for a complete
//! example; in short:
//!
//! ```
//! use zune_inflate::{DecodeStatus, StreamingDecoder};
//!
//! # let compressed = miniz_oxide::deflate::compress_to_vec(&[1_u8; 5000], 6);
//! let mut decoder = StreamingDecoder::new();
//! let mut output = vec![0_u8; 1024];
//! let mut chunks = compressed.chunks(100).peekable();
//!
//! 'stream: while let Some(chunk) = chunks.next() {
//!     let is_final = chunks.peek().is_none();
//!     loop {
//!         match decoder.decode_chunk(chunk, is_final, &mut output) {
//!             DecodeStatus::NeedsMoreInput => break,
//!             DecodeStatus::NeedsMoreOutput { at_least } => {
//!                 output.resize(output.len() + at_least.max(1024), 0)
//!             }
//!             DecodeStatus::Finished => break 'stream,
//!             status => panic!("{status:?}"),
//!         }
//!     }
//! }
//! output.truncate(decoder.current_dest_offset());
//! # assert_eq!(output, [1_u8; 5000]);
//! ```
//!
//! # Compressing
//!
//! ```
//! use zune_inflate::{DeflateDecoder, DeflateEncoder, DeflateEncodingOptions};
//!
//! let data = b"to be or not to be, that is the question".repeat(100);
//! let options = DeflateEncodingOptions::default().set_level(9);
//! let zlib = DeflateEncoder::new_with_options(&data, options).encode_zlib();
//! assert!(zlib.len() < data.len() / 10);
//! # assert_eq!(DeflateDecoder::new(&zlib).decode_zlib().unwrap(), data);
//! ```
//!
//! The level trades speed for size. Levels 1 to 3 use a fast match finder after
//! zstd's fast strategy, which looks each position up once; levels 4 to 9 use
//! hash chains with greedy (4) or lazy (5 to 9) parsing, with libdeflate's
//! settings and compression. Level 6 is the default. Either match finder can be
//! used at any level with [`DeflateEncodingOptions::set_match_finder`].
//!
//! # Errors
//!
//! On failure, [`errors::InflateDecodeErrors`] holds both the reason and the data
//! decoded before the error, so part of a damaged stream can be recovered.
//!
//! # Features
//!
//! - `zlib`: zlib decoding and encoding (Adler-32 checksums).
//! - `gzip`: gzip decoding and encoding (CRC-32 checksums).
//! - `std`: use the standard library. Without it the crate is `no_std` and needs
//!   only `alloc`.
//!
//! All are enabled by default. To use only zlib, for example:
//!
//! ```toml
//! zune-inflate = { version = "0.2", default-features = false, features = ["zlib"] }
//! ```
//!
//! # Alternatives
//!
//! - [libdeflate] (C), which this crate follows, has a near-optimal parser for
//!   levels 10 to 12; [libdeflater] provides Rust bindings for it.
//! - [flate2-rs] supports streaming compression and the `Read`/`Write` traits,
//!   with [miniz_oxide] or zlib-ng as backends.
//! - [fdeflate] is safe Rust tuned for PNG images. Its compressor trades ratio for
//!   speed: one block per stream, a fixed Huffman code trained on PNG data, and
//!   matches only for runs of zeros. Its decompressor reads any zlib stream.
//!
//! [libdeflate]: https://github.com/ebiggers/libdeflate
//! [libdeflater]: https://github.com/adamkewley/libdeflater
//! [flate2-rs]: https://github.com/rust-lang/flate2-rs
//! [miniz_oxide]: https://github.com/Frommi/miniz_oxide
//! [fdeflate]: https://github.com/image-rs/fdeflate
#![cfg_attr(not(feature = "std"), no_std)]
#![forbid(unsafe_code)]
extern crate alloc;
extern crate core;

pub use crate::decoder::{DeflateDecoder, DeflateOptions};
pub use crate::encoder::{DeflateEncoder, DeflateEncodingOptions, MatchFinder};
pub use crate::streaming_decoder::{DecodeStatus, StreamingDecoder};

mod bitstream;
mod constants;
mod crc;
mod decoder;
mod encoder;
pub mod errors;
mod gzip_constants;
mod streaming_decoder;
mod tests;
mod utils;
