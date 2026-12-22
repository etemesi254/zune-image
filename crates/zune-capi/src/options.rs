//! Options for decoding and encoding.
//!
//! Both are opaque, so options can be added without breaking callers: create one,
//! set what differs from the defaults, pass it to any number of calls, and free it.

use zune_core::options::{DecoderOptions, EncoderOptions};

use crate::enums::{ZImageColorspace, ZJpegScale, ZPngCompression};

/// How images are decoded, create one with `zil_decoder_options_new`
pub struct ZDecoderOptions(pub(crate) DecoderOptions);

/// How images are encoded, create one with `zil_encoder_options_new`
pub struct ZEncoderOptions(pub(crate) EncoderOptions);

/// The options behind a pointer, or the defaults if it is null
pub(crate) fn decoder_options(options: *const ZDecoderOptions) -> DecoderOptions {
    unsafe { options.as_ref() }.map_or_else(DecoderOptions::default, |options| options.0)
}

/// The options behind a pointer, or the defaults if it is null
pub(crate) fn encoder_options(options: *const ZEncoderOptions) -> EncoderOptions {
    unsafe { options.as_ref() }.map_or_else(EncoderOptions::default, |options| options.0)
}

fn change_decoder(
    options: *mut ZDecoderOptions, change: impl FnOnce(DecoderOptions) -> DecoderOptions
) {
    if let Some(options) = unsafe { options.as_mut() } {
        options.0 = change(options.0);
    }
}

fn change_encoder(
    options: *mut ZEncoderOptions, change: impl FnOnce(EncoderOptions) -> EncoderOptions
) {
    if let Some(options) = unsafe { options.as_mut() } {
        options.0 = change(options.0);
    }
}

/// Create decoder options with the default settings
///
/// Free them with `zil_decoder_options_free`
#[no_mangle]
pub extern "C" fn zil_decoder_options_new() -> *mut ZDecoderOptions {
    Box::into_raw(Box::new(ZDecoderOptions(DecoderOptions::default())))
}

/// Free decoder options, does nothing if they are null
#[no_mangle]
pub extern "C" fn zil_decoder_options_free(options: *mut ZDecoderOptions) {
    if !options.is_null() {
        drop(unsafe { Box::from_raw(options) });
    }
}

/// Refuse images larger than this, 16384 x 16384 by default
#[no_mangle]
pub extern "C" fn zil_decoder_options_set_max_dimensions(
    options: *mut ZDecoderOptions, max_width: usize, max_height: usize
) {
    change_decoder(options, |o| o.set_max_width(max_width).set_max_height(max_height));
}

/// Whether damaged or non-conforming files are errors, checksums included. `false` by
/// default: as much as possible is decoded
#[no_mangle]
pub extern "C" fn zil_decoder_options_set_strict(options: *mut ZDecoderOptions, strict: bool) {
    change_decoder(options, |o| o.set_strict_mode(strict));
}

/// Whether to decode every frame of an animation, `true` by default. If `false`, only the
/// first one is
#[no_mangle]
pub extern "C" fn zil_decoder_options_set_decode_animated(
    options: *mut ZDecoderOptions, animated: bool
) {
    change_decoder(options, |o| {
        o.png_set_decode_animated(animated)
            .gif_set_decode_animated(animated)
            .jxl_set_decode_animated(animated)
    });
}

/// The largest a compressed stream inside a file (e.g. a PNG's pixels) may decompress to, in
/// bytes. 1 GiB by default
#[no_mangle]
pub extern "C" fn zil_decoder_options_set_inflate_limit(
    options: *mut ZDecoderOptions, limit: usize
) {
    change_decoder(options, |o| o.inflate_set_limit(limit));
}

/// Whether to decode 16 bit PNGs as 8 bit ones, `false` by default
#[no_mangle]
pub extern "C" fn zil_decoder_options_set_png_strip_to_8bit(
    options: *mut ZDecoderOptions, strip: bool
) {
    change_decoder(options, |o| o.png_set_strip_to_8bit(strip));
}

/// Whether to give PNGs without alpha an opaque alpha channel, `false` by default
#[no_mangle]
pub extern "C" fn zil_decoder_options_set_png_add_alpha(
    options: *mut ZDecoderOptions, add_alpha: bool
) {
    change_decoder(options, |o| o.png_set_add_alpha_channel(add_alpha));
}

/// The colorspace JPEGs are decoded to, `ZilRGB` by default. `ZilLuma` is a faster way to a
/// grayscale image than converting it later
#[no_mangle]
pub extern "C" fn zil_decoder_options_set_jpeg_colorspace(
    options: *mut ZDecoderOptions, colorspace: ZImageColorspace
) {
    change_decoder(options, |o| o.jpeg_set_out_colorspace(colorspace.to_colorspace()));
}

/// Decode JPEGs at a fraction of their size, e.g. for thumbnails
#[no_mangle]
pub extern "C" fn zil_decoder_options_set_jpeg_scale(
    options: *mut ZDecoderOptions, scale: ZJpegScale
) {
    change_decoder(options, |o| o.jpeg_set_scale(scale.to_scale()));
}

/// How many scans a progressive JPEG may have, 100 by default
#[no_mangle]
pub extern "C" fn zil_decoder_options_set_jpeg_max_scans(
    options: *mut ZDecoderOptions, max_scans: usize
) {
    change_decoder(options, |o| o.jpeg_set_max_scans(max_scans));
}

/// Create encoder options with the default settings
///
/// Free them with `zil_encoder_options_free`
#[no_mangle]
pub extern "C" fn zil_encoder_options_new() -> *mut ZEncoderOptions {
    Box::into_raw(Box::new(ZEncoderOptions(EncoderOptions::default())))
}

/// Free encoder options, does nothing if they are null
#[no_mangle]
pub extern "C" fn zil_encoder_options_free(options: *mut ZEncoderOptions) {
    if !options.is_null() {
        drop(unsafe { Box::from_raw(options) });
    }
}

/// JPEG quality, 1 to 100, 80 by default
#[no_mangle]
pub extern "C" fn zil_encoder_options_set_quality(options: *mut ZEncoderOptions, quality: u8) {
    change_encoder(options, |o| o.set_quality(quality.clamp(1, 100)));
}

/// How hard GIF, TIFF and JPEG XL encoders work for smaller files, 4 by default. PNG has
/// `zil_encoder_options_set_png_compression`
#[no_mangle]
pub extern "C" fn zil_encoder_options_set_effort(options: *mut ZEncoderOptions, effort: u8) {
    change_encoder(options, |o| o.set_effort(effort));
}

/// The number of threads TIFF and JPEG XL encoders may use, 4 by default
#[no_mangle]
pub extern "C" fn zil_encoder_options_set_num_threads(
    options: *mut ZEncoderOptions, threads: u8
) {
    change_encoder(options, |o| o.set_num_threads(threads));
}

/// Whether to leave out metadata such as EXIF and the ICC profile, `false` by default
#[no_mangle]
pub extern "C" fn zil_encoder_options_set_strip_metadata(
    options: *mut ZEncoderOptions, strip: bool
) {
    change_encoder(options, |o| o.set_strip_metadata(strip));
}

/// Whether to write progressive JPEGs, `false` by default
#[no_mangle]
pub extern "C" fn zil_encoder_options_set_jpeg_progressive(
    options: *mut ZEncoderOptions, progressive: bool
) {
    change_encoder(options, |o| o.set_jpeg_encode_progressive(progressive));
}

/// Whether to optimize the Huffman tables of JPEGs, which gives smaller files but takes
/// longer. `false` by default
#[no_mangle]
pub extern "C" fn zil_encoder_options_set_jpeg_optimize_huffman(
    options: *mut ZEncoderOptions, optimize: bool
) {
    change_encoder(options, |o| o.set_jpeg_optimized_huffman_tables(optimize));
}

/// How hard to compress PNGs, `ZilPngBalanced` by default
#[no_mangle]
pub extern "C" fn zil_encoder_options_set_png_compression(
    options: *mut ZEncoderOptions, compression: ZPngCompression
) {
    change_encoder(options, |o| o.set_png_compression_level(compression.to_compression()));
}

/// Whether to dither GIF frames of more than 256 colors, `false` by default
#[no_mangle]
pub extern "C" fn zil_encoder_options_set_gif_dither(options: *mut ZEncoderOptions, dither: bool) {
    change_encoder(options, |o| o.set_gif_dither(dither));
}

/// How bright white is meant to be shown, in nits. Written by JPEG XL
#[no_mangle]
pub extern "C" fn zil_encoder_options_set_intensity_target(
    options: *mut ZEncoderOptions, nits: f32
) {
    change_encoder(options, |o| o.set_intensity_target(nits));
}
