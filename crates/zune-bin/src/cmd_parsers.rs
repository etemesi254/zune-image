/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use clap::ArgMatches;
use zune_core::colorspace::ColorSpace;
use zune_core::options::{DecoderOptions, EncoderOptions, PngCompression};

pub mod global_options;

pub mod filters;
pub mod operations;
pub mod spec;

pub fn decoder_options(options: &ArgMatches) -> DecoderOptions {
    let max_width = *options.get_one::<usize>("max-width").unwrap();
    let max_height = *options.get_one::<usize>("max-height").unwrap();
    let use_unsafe = !*options.get_one::<bool>("safe").unwrap();
    let strict_mode = *options.get_one::<bool>("strict").unwrap();
    let jpeg_grayscale = *options.get_one::<bool>("jpeg-grayscale").unwrap_or(&false);
    let png_ignore_crc = *options.get_one::<bool>("png-ignore-crc").unwrap();

    let hevc_software = *options
        .get_one::<bool>("hevc-software-decode")
        .unwrap_or(&false);

    let mut options = DecoderOptions::new_cmd()
        .set_max_height(max_height)
        .set_max_width(max_width)
        .set_use_unsafe(use_unsafe)
        .set_strict_mode(strict_mode)
        .hvec_set_use_videotoolbox(!hevc_software)
        .png_set_confirm_crc(!png_ignore_crc);

    if jpeg_grayscale {
        options = options.jpeg_set_out_colorspace(ColorSpace::Luma);
    }
    options
}

pub fn encoder_options(options: &ArgMatches) -> EncoderOptions {
    let quality = *options.get_one::<u8>("quality").unwrap();
    let encode_threads = *options.get_one::<u8>("encode-threads").unwrap();
    let effort = *options.get_one::<u8>("effort").unwrap();

    let progressive = *options.get_one::<bool>("progressive").unwrap_or(&false);
    let strip_metadata = *options.get_one::<bool>("strip").unwrap_or(&false);

    EncoderOptions::default()
        .set_quality(quality)
        .set_num_threads(encode_threads)
        .set_effort(effort)
        .set_png_compression_level(png_compression_for_effort(effort))
        .set_strip_metadata(strip_metadata)
        .set_jpeg_encode_progressive(progressive)

}

/// The PNG compression level for `--effort`, read like a zlib level: 0 stores
/// the data uncompressed, 1 and 2 are the fastest, 3 is fast, 4 to 6 (4 is the
/// default) balance speed and size, and 7 and above compress hardest.
pub fn png_compression_for_effort(effort: u8) -> PngCompression {
    match effort {
        0 => PngCompression::NoCompression,
        1 | 2 => PngCompression::Fastest,
        3 => PngCompression::Fast,
        4..=6 => PngCompression::Balanced,
        _ => PngCompression::High
    }
}

#[cfg(test)]
mod tests {
    use zune_core::options::PngCompression;

    use super::png_compression_for_effort;

    #[test]
    fn effort_maps_to_png_compression() {
        assert_eq!(png_compression_for_effort(0), PngCompression::NoCompression);
        assert_eq!(png_compression_for_effort(2), PngCompression::Fastest);
        assert_eq!(png_compression_for_effort(3), PngCompression::Fast);
        // the default effort keeps the default compression
        assert_eq!(png_compression_for_effort(4), PngCompression::default());
        assert_eq!(png_compression_for_effort(9), PngCompression::High);
        assert_eq!(png_compression_for_effort(255), PngCompression::High);
    }
}
