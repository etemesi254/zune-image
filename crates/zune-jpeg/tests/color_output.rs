/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::errors::DecodeErrors;
use zune_jpeg::JpegDecoder;

const FIXTURES: [(&str, &[u8], (usize, usize)); 7] = [
    (
        "baseline 4:4:4",
        include_bytes!("../../../test-images/jpeg/tiny_non_interleaved_444.jpg"),
        (16, 16),
    ),
    (
        "baseline 4:2:2",
        include_bytes!("../../../test-images/jpeg/non_interleaved_422_64x64.jpg"),
        (64, 64),
    ),
    (
        "baseline 4:2:0",
        include_bytes!("../../../test-images/jpeg/non_interleaved_420_64x64.jpg"),
        (64, 64),
    ),
    (
        "baseline odd-width SIMD tail",
        include_bytes!("../../../test-images/jpeg/non_interleaved_422_65x65.jpg"),
        (65, 65),
    ),
    (
        "progressive 4:4:4 SIMD tail",
        include_bytes!("../../../test-images/jpeg/progressive_dc_huffman_table_1.jpg"),
        (650, 470),
    ),
    (
        "progressive 4:2:0",
        include_bytes!("../../../test-images/jpeg/progressive_restart_420.jpg"),
        (256, 256),
    ),
    (
        "progressive odd-width SIMD tail",
        include_bytes!("../../../test-images/jpeg/synthetic_image.jpg"),
        (533, 800),
    ),
];

fn decode(data: &[u8], colorspace: ColorSpace) -> (Vec<u8>, (usize, usize)) {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(colorspace);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    let output = decoder.decode().unwrap();
    (output, decoder.dimensions().unwrap())
}

fn decode_into(data: &[u8], colorspace: ColorSpace) -> (Vec<u8>, (usize, usize)) {
    let options = DecoderOptions::default().jpeg_set_out_colorspace(colorspace);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    decoder.decode_headers().unwrap();
    let dimensions = decoder.dimensions().unwrap();
    let mut output = vec![0; decoder.output_buffer_size().unwrap()];
    decoder.decode_into(&mut output).unwrap();
    (output, dimensions)
}

#[test]
fn bgr_matches_rgb_with_red_and_blue_reversed() {
    for (name, data, expected_dimensions) in FIXTURES {
        let (rgb, rgb_dimensions) = decode(data, ColorSpace::RGB);
        let (bgr, bgr_dimensions) = decode_into(data, ColorSpace::BGR);

        assert_eq!(rgb_dimensions, expected_dimensions, "{name}");
        assert_eq!(bgr_dimensions, expected_dimensions, "{name}");
        assert_eq!(bgr.len(), rgb.len(), "{name}");
        for (pixel_index, (rgb, bgr)) in rgb.chunks_exact(3).zip(bgr.chunks_exact(3)).enumerate() {
            assert_eq!(bgr, [rgb[2], rgb[1], rgb[0]], "{name}: pixel {pixel_index}");
        }
    }
}

#[test]
fn bgra_matches_rgba_with_red_and_blue_reversed_and_opaque_alpha() {
    for (name, data, expected_dimensions) in FIXTURES {
        let (rgba, rgba_dimensions) = decode_into(data, ColorSpace::RGBA);
        let (bgra, bgra_dimensions) = decode(data, ColorSpace::BGRA);

        assert_eq!(rgba_dimensions, expected_dimensions, "{name}");
        assert_eq!(bgra_dimensions, expected_dimensions, "{name}");
        assert_eq!(bgra.len(), rgba.len(), "{name}");
        for (pixel_index, (rgba, bgra)) in
            rgba.chunks_exact(4).zip(bgra.chunks_exact(4)).enumerate()
        {
            assert_eq!(
                bgra,
                [rgba[2], rgba[1], rgba[0], 255],
                "{name}: pixel {pixel_index}"
            );
        }
    }
}

#[test]
fn bgr_decode_into_replay_is_stable() {
    fn assert_replay_stable(name: &str, data: &[u8]) {
        let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::BGR);
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
        decoder.decode_headers().unwrap();
        let mut first = vec![0; decoder.output_buffer_size().unwrap()];
        decoder.decode_into(&mut first).unwrap();
        let mut replay = vec![0; decoder.output_buffer_size().unwrap()];
        decoder.decode_into(&mut replay).unwrap();
        assert_eq!(replay, first, "{name}");
    }

    for (name, data, _) in FIXTURES {
        assert_replay_stable(name, data);
    }
    assert_replay_stable(
        "malformed progressive checkpoint replay",
        include_bytes!("../../../test-images/jpeg/progressive_replay_checkpoint.jpg")
    );
}

#[test]
fn luma_matches_y_of_ycbcr_for_vertically_sampled_images() {
    // Grayscale output of a vertically sampled image must be its Y channel, not other rows.
    let fixtures: [(&str, &[u8], (usize, usize)); 3] = [
        (
            "baseline non-interleaved 4:4:0",
            include_bytes!("../../../test-images/jpeg/non_interleaved_440_64x64.jpg"),
            (64, 64)
        ),
        (
            "progressive 4:4:0",
            include_bytes!("../../../test-images/jpeg/progressive_440_65x65.jpg"),
            (65, 65)
        ),
        (
            "progressive 4:2:0",
            include_bytes!("../../../test-images/jpeg/progressive_restart_420.jpg"),
            (256, 256)
        )
    ];
    for (name, data, expected_dimensions) in fixtures {
        let (luma, luma_dimensions) = decode(data, ColorSpace::Luma);
        let (ycbcr, _) = decode_into(data, ColorSpace::YCbCr);

        assert_eq!(luma_dimensions, expected_dimensions, "{name}");
        assert_eq!(luma.len() * 3, ycbcr.len(), "{name}");
        for (pixel_index, (luma, ycbcr)) in luma.iter().zip(ycbcr.chunks_exact(3)).enumerate() {
            assert_eq!(*luma, ycbcr[0], "{name}: pixel {pixel_index}");
        }
    }
}

#[test]
fn luma_matches_y_of_ycbcr_for_truncated_vertically_sampled_images() {
    let fixtures: [(&str, &[u8], Option<usize>); 3] = [
        (
            "baseline 4:2:0",
            include_bytes!("../../../test-images/jpeg/2029.jpg"),
            Some(include_bytes!("../../../test-images/jpeg/2029.jpg").len() / 2)
        ),
        (
            "baseline 4:4:0",
            include_bytes!("../../../test-images/jpeg/medium_vertical_samp_2500x1786.jpg"),
            Some(
                include_bytes!("../../../test-images/jpeg/medium_vertical_samp_2500x1786.jpg")
                    .len()
                    / 2
            )
        ),
        (
            "baseline narrow 4:2:0",
            include_bytes!("../../../test-images/jpeg/fancy_narrow_420_4x67.jpg"),
            None
        )
    ];

    for (name, jpeg, explicit_cut) in fixtures {
        let cut = explicit_cut.unwrap_or_else(|| {
            let mut pos = 2;
            let entropy_start = loop {
                assert_eq!(jpeg[pos], 0xff, "{name}: expected marker at {pos}");
                let marker = jpeg[pos + 1];
                let len = usize::from(u16::from_be_bytes([jpeg[pos + 2], jpeg[pos + 3]]));
                if marker == 0xda {
                    break pos + 2 + len;
                }
                pos += 2 + len;
            };
            entropy_start + (jpeg.len() - entropy_start) / 2
        });
        let truncated = &jpeg[..cut];
        let (luma, luma_dimensions) = decode(truncated, ColorSpace::Luma);
        let (ycbcr, ycbcr_dimensions) = decode_into(truncated, ColorSpace::YCbCr);
        let (rgb, rgb_dimensions) = decode(truncated, ColorSpace::RGB);

        assert_eq!(luma_dimensions, ycbcr_dimensions, "{name}");
        assert_eq!(luma_dimensions, rgb_dimensions, "{name}");
        assert_eq!(luma.len() * 3, ycbcr.len(), "{name}");
        assert_eq!(rgb.len(), ycbcr.len(), "{name}");

        for (pixel_index, (luma, ycbcr)) in luma.iter().zip(ycbcr.chunks_exact(3)).enumerate() {
            assert_eq!(*luma, ycbcr[0], "{name}: pixel {pixel_index}");
        }

        // Verify RGB also flushed the delayed boundary rows rather than leaving them at 128.
        let (width, _) = luma_dimensions;
        let last_non_neutral_luma_row = luma
            .chunks_exact(width)
            .rposition(|row| row.iter().any(|&v| v != 128))
            .expect("truncated image should have decoded rows");
        let rgb_row = &rgb[last_non_neutral_luma_row * width * 3
            ..(last_non_neutral_luma_row + 1) * width * 3];
        assert!(
            rgb_row.iter().any(|&v| v != 128),
            "{name}: RGB left delayed boundary row {last_non_neutral_luma_row} at neutral 128"
        );
    }
}

// Interleaved baseline YCbCr with two Y blocks per MCU (4:4:0 when y_h=1, y_v=2;
// 4:2:2 when y_h=2, y_v=1): first Y block DC 40, second Y block DC 0, flat chroma, zero AC.
fn baseline_two_y_block_mcu(width: u16, height: u16, y_h: u8, y_v: u8) -> Vec<u8> {
    assert_eq!(y_h * y_v, 2);
    let mut out = vec![0xFF, 0xD8, 0xFF, 0xDB, 0, 67, 0];
    out.extend([1; 64]);
    out.extend([0xFF, 0xC0, 0, 17, 8]);
    out.extend(height.to_be_bytes());
    out.extend(width.to_be_bytes());
    out.extend([3, 1, (y_h << 4) | y_v, 0, 2, 0x11, 0, 3, 0x11, 0]);
    // DC: category 0 is `0`, category 6 is `10`. AC: end of block is `0`.
    out.extend([0xFF, 0xC4, 0, 21, 0x00, 1, 1]);
    out.extend([0; 14]);
    out.extend([0x00, 0x06]);
    out.extend([0xFF, 0xC4, 0, 20, 0x10, 1]);
    out.extend([0; 15]);
    out.push(0x00);
    out.extend([0xFF, 0xDA, 0, 12, 3, 1, 0x00, 2, 0x00, 3, 0x00, 0, 63, 0]);
    // Y: +40, then -40; Cb, Cr: 0; every block then ends.
    let mcu = "10101000".to_owned() + "0" + "10010111" + "0" + "00" + "00";
    let mcus = usize::from(width).div_ceil(usize::from(y_h) * 8)
        * usize::from(height).div_ceil(usize::from(y_v) * 8);
    let mut bits = mcu.repeat(mcus);
    while bits.len() % 8 != 0 {
        bits.push('1');
    }
    for chunk in bits.as_bytes().chunks(8) {
        let byte = u8::from_str_radix(core::str::from_utf8(chunk).unwrap(), 2).unwrap();
        out.push(byte);
        if byte == 0xFF {
            out.push(0);
        }
    }
    out.extend([0xFF, 0xD9]);
    out
}

#[test]
fn strict_luma_matches_y_of_ycbcr_for_interleaved_440_images() {
    fn decode_strict(data: &[u8], colorspace: ColorSpace) -> Vec<u8> {
        let options = DecoderOptions::default()
            .jpeg_set_out_colorspace(colorspace)
            .set_strict_mode(true);
        JpegDecoder::new_with_options(ZCursor::new(data), options)
            .decode()
            .unwrap()
    }

    let mut images = vec![(
        "progressive 65x65".to_owned(),
        include_bytes!("../../../test-images/jpeg/progressive_440_65x65.jpg").to_vec()
    )];
    for (width, height) in [(1, 1), (8, 16), (3, 13), (17, 40)] {
        let name = format!("baseline {width}x{height}");
        images.push((name, baseline_two_y_block_mcu(width, height, 1, 2)));
    }
    for (name, data) in images {
        let luma = decode_strict(&data, ColorSpace::Luma);
        let ycbcr = decode_strict(&data, ColorSpace::YCbCr);
        let y: Vec<u8> = ycbcr.iter().step_by(3).copied().collect();
        assert_eq!(luma, y, "{name}");
    }
}

#[test]
fn luma_matches_y_of_ycbcr_for_interleaved_422_images() {
    fn decode_mode(data: &[u8], colorspace: ColorSpace, strict: bool) -> Vec<u8> {
        let options = DecoderOptions::default()
            .jpeg_set_out_colorspace(colorspace)
            .set_strict_mode(strict);
        JpegDecoder::new_with_options(ZCursor::new(data), options)
            .decode()
            .unwrap()
    }

    let mut images = vec![
        (
            "baseline 4x3 fixture".to_owned(),
            include_bytes!("../../../test-images/jpeg/fancy_narrow_422_4x3.jpg").to_vec()
        ),
        (
            "progressive 65x67 fixture".to_owned(),
            include_bytes!("../../../test-images/jpeg/progressive_422_65x67.jpg").to_vec()
        )
    ];
    for (width, height) in [(1, 1), (16, 8), (13, 9), (33, 17)] {
        let name = format!("baseline {width}x{height}");
        images.push((name, baseline_two_y_block_mcu(width, height, 2, 1)));
    }
    for (name, data) in images {
        for strict in [false, true] {
            let luma = decode_mode(&data, ColorSpace::Luma, strict);
            let ycbcr = decode_mode(&data, ColorSpace::YCbCr, strict);
            let y: Vec<u8> = ycbcr.iter().step_by(3).copied().collect();
            assert_eq!(luma, y, "{name} (strict={strict})");
        }
    }
}

// 33x35 images with a chroma component that has larger sampling factors than Y.
// The names give the sample ratio of Y.
fn images_with_sampled_y() -> [(&'static str, &'static [u8]); 7] {
    [
        (
            "H",
            include_bytes!("../../../test-images/jpeg/luma_sampled_h_33x35.jpg")
        ),
        (
            "V",
            include_bytes!("../../../test-images/jpeg/luma_sampled_v_33x35.jpg")
        ),
        (
            "HV",
            include_bytes!("../../../test-images/jpeg/luma_sampled_hv_33x35.jpg")
        ),
        (
            "Generic",
            include_bytes!("../../../test-images/jpeg/luma_sampled_generic_33x35.jpg")
        ),
        (
            "H with vertically sampled chroma",
            include_bytes!("../../../test-images/jpeg/luma_sampled_h_chroma_v_33x35.jpg")
        ),
        (
            "Generic with vertically sampled chroma",
            include_bytes!("../../../test-images/jpeg/luma_sampled_generic_chroma_v_33x35.jpg")
        ),
        (
            "progressive HV",
            include_bytes!("../../../test-images/jpeg/luma_sampled_hv_progressive_33x35.jpg")
        )
    ]
}

#[test]
fn luma_matches_y_of_ycbcr_when_y_has_fewer_samples_than_chroma() {
    for (name, data) in images_with_sampled_y() {
        // A truncated image also flushes the rows that wait for the next MCU row.
        for data in [data, &data[..data.len() - 10]] {
            let (luma, dimensions) = decode(data, ColorSpace::Luma);
            let (ycbcr, _) = decode_into(data, ColorSpace::YCbCr);
            let y: Vec<u8> = ycbcr.iter().step_by(3).copied().collect();

            assert_eq!(dimensions, (33, 35), "{name}");
            assert!(luma == y, "{name}, {} bytes", data.len());
        }
    }
}

#[test]
fn scanlines_match_decode_when_y_has_fewer_samples_than_chroma() {
    for (name, data) in images_with_sampled_y() {
        for colorspace in [ColorSpace::Luma, ColorSpace::RGB] {
            let (expected, (width, _)) = decode(data, colorspace);
            let stride = width * colorspace.num_components();
            let options = DecoderOptions::default().jpeg_set_out_colorspace(colorspace);
            let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
            decoder.decode_headers().unwrap();

            let mut session = decoder.scanline_output();
            let mut output = vec![0; expected.len()];
            for row in output.chunks_exact_mut(stride) {
                session.read_scanlines(row, stride).unwrap();
            }
            assert!(output == expected, "{name}, {colorspace:?}");
        }
    }
}

#[test]
fn luma_matches_y_of_ycbcr_when_scan_ends_before_next_restart() {
    let original = include_bytes!("../../../test-images/jpeg/scan_after_complete_scan.jpg");
    // Trimmed variant removes extraneous bytes between row 5's entropy data (0x1437) and
    // the following DAC+SOS markers (0x1b23) so `refill()` latches DAC directly instead of
    // falling back to `get_marker()`.
    let mut immediate_marker = Vec::with_capacity(0x1437 + (original.len() - 0x1b23));
    immediate_marker.extend_from_slice(&original[..0x1437]);
    immediate_marker.extend_from_slice(&original[0x1b23..]);

    for (name, data) in [
        ("get_marker fallback", original.as_slice()),
        ("refill lookahead", immediate_marker.as_slice())
    ] {
        let (luma, luma_dimensions) = decode(data, ColorSpace::Luma);
        let (ycbcr, ycbcr_dimensions) = decode_into(data, ColorSpace::YCbCr);

        assert_eq!(luma_dimensions, (65, 65), "{name}");
        assert_eq!(ycbcr_dimensions, (65, 65), "{name}");
        assert_eq!(luma.len() * 3, ycbcr.len(), "{name}");
        for (pixel_index, (luma, ycbcr)) in luma.iter().zip(ycbcr.chunks_exact(3)).enumerate() {
            assert_eq!(*luma, ycbcr[0], "{name}: pixel {pixel_index}");
        }
    }
}

#[test]
fn unsupported_lumaa_output_is_an_error_for_vertically_subsampled_images() {
    // 4:2:0: vertically subsampled chroma used to panic on carry-over of rows never decoded
    let data = include_bytes!("../../../test-images/jpeg/non_interleaved_420_64x64.jpg");
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::LumaA);
    let err = JpegDecoder::new_with_options(ZCursor::new(data.as_slice()), options)
        .decode()
        .expect_err("LumaA output from YCbCr is not implemented");
    match err {
        DecodeErrors::Format(msg) => {
            assert_eq!(msg, "Unimplemented colorspace mapping from YCbCr to LumaA")
        }
        other => panic!("expected DecodeErrors::Format, got {other:?}")
    }
}

#[test]
fn unsupported_lumaa_output_is_an_error_for_horizontally_sampled_components() {
    // Interleaved, sampling 1x1, 2x1, 1x2: the 2x1 component is up-sampled horizontally while
    // another one is sampled vertically. Its row carry-over used to run although LumaA leaves
    // it undecoded, and panicked on the empty buffer.
    let data = include_bytes!("../../../test-images/jpeg/lumaa_h_sampled_unused_component.jpg");
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::LumaA);
    let err = JpegDecoder::new_with_options(ZCursor::new(data.as_slice()), options)
        .decode()
        .expect_err("LumaA output from YCbCr is not implemented");
    match err {
        DecodeErrors::Format(msg) => {
            assert_eq!(msg, "Unimplemented colorspace mapping from YCbCr to LumaA")
        }
        other => panic!("expected DecodeErrors::Format, got {other:?}")
    }
}

#[test]
fn generic_upsampling_preserves_delayed_boundary_rows() {
    let data = include_bytes!("../../../test-images/jpeg/issue_482_mixed_sampling.jpg");
    let reference = include_bytes!("../../../test-images/jpeg/issue_482_mixed_sampling.rgb");
    let (actual, dimensions) = decode(data, ColorSpace::RGB);

    assert_eq!(dimensions, (40, 24));
    assert_eq!(actual.len(), reference.len());

    let differences: Vec<u8> = actual
        .iter()
        .zip(reference)
        .map(|(actual, reference)| actual.abs_diff(*reference))
        .collect();
    let max_difference = differences.iter().copied().max().unwrap_or(0);
    let mean_difference =
        differences.iter().map(|difference| f64::from(*difference)).sum::<f64>()
            / differences.len() as f64;

    assert!(max_difference <= 8, "max channel difference {max_difference}");
    assert!(mean_difference < 3.0, "mean channel difference {mean_difference}");

    let row_bytes = 40 * 3;
    let delayed_rows = &differences[14 * row_bytes..16 * row_bytes];
    let delayed_max = delayed_rows.iter().copied().max().unwrap_or(0);
    assert!(
        delayed_max <= 8,
        "delayed MCU-boundary rows differ by {delayed_max}"
    );
}

fn two_component_fixture() -> Vec<u8> {
    let data = include_bytes!("../../../test-images/jpeg/tiny_non_interleaved_444.jpg");
    // SOF0 at offset 158 has 3 components; keep the first 2 and drop the 3rd scan (at offset 661).
    let sof = 158;
    let third_sos = 661;
    assert_eq!(&data[sof..sof + 4], &[0xFF, 0xC0, 0x00, 0x11]);
    assert_eq!(data[sof + 9], 3);
    assert_eq!(&data[third_sos..third_sos + 2], &[0xFF, 0xDA]);

    let mut out = Vec::with_capacity(data.len() - 30);
    out.extend_from_slice(&data[..sof]);
    out.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x0E]);
    out.extend_from_slice(&data[sof + 4..sof + 9]);
    out.push(2);
    out.extend_from_slice(&data[sof + 10..sof + 16]);
    out.extend_from_slice(&data[sof + 19..third_sos]);
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

#[test]
fn multiband_two_component_rejects_mismatched_output_colorspaces() {
    let data = two_component_fixture();

    for out_cs in [ColorSpace::RGB, ColorSpace::RGBA, ColorSpace::Luma] {
        let options = DecoderOptions::default().jpeg_set_out_colorspace(out_cs);
        let err = JpegDecoder::new_with_options(ZCursor::new(data.as_slice()), options)
            .decode()
            .expect_err("MultiBand(2) must reject non-2-channel packed output");
        match err {
            DecodeErrors::Format(msg) => {
                assert_eq!(
                    msg,
                    format!("Unimplemented colorspace mapping from MultiBand(2) to {out_cs:?}")
                );
            }
            other => panic!("expected DecodeErrors::Format for {out_cs:?}, got {other:?}")
        }
    }

    // 2-channel packed outputs and raw plane decoding keep working.
    for out_cs in [
        ColorSpace::LumaA,
        ColorSpace::MultiBand(core::num::NonZeroU32::new(2).unwrap())
    ] {
        let options = DecoderOptions::default().jpeg_set_out_colorspace(out_cs);
        let pixels = JpegDecoder::new_with_options(ZCursor::new(data.as_slice()), options)
            .decode()
            .expect("MultiBand(2) should decode into 2-channel output");
        assert_eq!(pixels.len(), 16 * 16 * 2);
        assert!(pixels.iter().any(|&b| b != 0));
    }

    let mut raw_decoder = JpegDecoder::new(ZCursor::new(data.as_slice()));
    raw_decoder.decode_headers().expect("decode_headers");
    let mut raw = raw_decoder.raw_output();
    let n = raw.num_components().expect("num_components");
    assert_eq!(n, 2);
    let layout = raw.layout().expect("raw layout");
    let mut planes: Vec<Vec<u8>> = (0..n).map(|i| vec![0u8; layout[i].byte_size]).collect();
    let mut refs: Vec<&mut [u8]> = planes.iter_mut().map(Vec::as_mut_slice).collect();
    raw.decode_into_planes(&mut refs)
        .expect("raw_output should still decode MultiBand(2)");
}
