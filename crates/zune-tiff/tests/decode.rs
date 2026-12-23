/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
//! Decoding the files in `test-images/tiff`. They were written by libtiff,
//! tifffile and a script, most of them from the same photo or bilevel image, so
//! that they can be compared with each other.

use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::{ZByteReaderTrait, ZCursor};
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_core::result::DecodingResult;
use zune_tiff::{
    tags, Alpha, Compression, Photometric, Region, TagValue, TiffDecoder, TiffDecoderErrors,
    TiffSamples,
};

const WIDTH: usize = 97;
const HEIGHT: usize = 61;

fn read(name: &str) -> Vec<u8> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-images/tiff/");
    std::fs::read(format!("{path}{name}.tif")).unwrap()
}

fn decoder(data: &[u8]) -> TiffDecoder<ZCursor<&[u8]>> {
    let mut decoder = TiffDecoder::new(ZCursor::new(data));
    decoder.decode_headers().unwrap();
    decoder
}

fn decode(name: &str) -> (ColorSpace, DecodingResult) {
    let data = read(name);
    let mut decoder = decoder(&data);
    let pixels = decoder.decode().unwrap();
    (decoder.colorspace().unwrap(), pixels)
}

fn decode_u8(name: &str, colorspace: ColorSpace) -> Vec<u8> {
    let (found, pixels) = decode(name);
    assert_eq!(found, colorspace, "{name}");
    pixels.u8().unwrap()
}

/// Any result as floats from 0 to 1
fn to_floats(pixels: DecodingResult) -> Vec<f32> {
    match pixels {
        DecodingResult::U8(v) => v.iter().map(|&v| f32::from(v) / 255.0).collect(),
        DecodingResult::U16(v) => v.iter().map(|&v| f32::from(v) / 65535.0).collect(),
        DecodingResult::F32(v) => v,
        _ => unreachable!(),
    }
}

/// The photo as RGB
fn photo() -> Vec<u8> {
    decode_u8("rgb_none", ColorSpace::RGB)
}

/// The photo in grayscale
fn gray_photo() -> Vec<u8> {
    decode_u8("gray_missing_tags", ColorSpace::Luma)
}

fn assert_close(a: &[f32], b: &[f32], max: f32, mean: f32, name: &str) {
    assert_eq!(a.len(), b.len(), "{name}");
    let differences = a.iter().zip(b).map(|(a, b)| (a - b).abs());
    let largest = differences.clone().fold(0.0, f32::max);
    let average = differences.sum::<f32>() / a.len() as f32;
    assert!(
        largest <= max && average <= mean,
        "{name}: max {largest}, mean {average}"
    );
}

#[test]
fn fax_files_decode_like_the_uncompressed_one() {
    let expected = decode_u8("bilevel_none", ColorSpace::Luma);
    assert!(expected.iter().all(|&v| v == 0 || v == 255));
    for name in [
        "bilevel_rle",
        "bilevel_g3",
        "bilevel_g3_2d_fill",
        "bilevel_g4",
        "bilevel_g4_low_bit_first",
        "bilevel_packbits_white_is_zero",
    ] {
        assert!(decode_u8(name, ColorSpace::Luma) == expected, "{name}");
    }
}

#[test]
fn layouts_and_compressions_give_the_same_photo() {
    let expected = photo();
    assert_eq!(expected.len(), WIDTH * HEIGHT * 3);
    for name in [
        "rgb_packbits",
        "rgb_lzw_predictor",
        "rgb_deflate_predictor_tiles_be",
        "rgb_planar_lzw",
        "rgb_planar_tiles_big",
        // the fourth sample is not alpha, and left out
        "rgb_infrared",
    ] {
        assert!(decode_u8(name, ColorSpace::RGB) == expected, "{name}");
    }
    let gray = gray_photo();
    assert!(decode_u8("gray_old_lzw", ColorSpace::Luma) == gray);
}

#[test]
fn alpha_is_found_and_its_kind_known() {
    let expected = photo();
    for (name, alpha) in [
        ("rgba_straight", Alpha::Straight),
        ("rgba_premultiplied", Alpha::Premultiplied),
    ] {
        let data = read(name);
        let mut decoder = decoder(&data);
        assert_eq!(decoder.info().unwrap().alpha, alpha);
        assert_eq!(decoder.is_premultiplied(), alpha == Alpha::Premultiplied);
        assert_eq!(decoder.colorspace(), Some(ColorSpace::RGBA));
        let pixels = decoder.decode().unwrap().u8().unwrap();
        for (p, e) in pixels.chunks_exact(4).zip(expected.chunks_exact(3)) {
            for c in 0..3 {
                let e = if alpha == Alpha::Premultiplied {
                    (f32::from(e[c]) * f32::from(p[3]) / 255.0).round() as u8
                } else {
                    e[c]
                };
                assert!(p[c].abs_diff(e) <= 1, "{name}");
            }
        }
    }
}

#[test]
fn depths_are_scaled_to_the_full_range() {
    let gray: Vec<f32> = gray_photo().iter().map(|&v| f32::from(v) / 255.0).collect();
    let rgb: Vec<f32> = photo().iter().map(|&v| f32::from(v) / 255.0).collect();
    for (name, bits, depth) in [
        ("gray_2", 2, BitDepth::Eight),
        ("gray_4", 4, BitDepth::Eight),
        ("gray_6", 6, BitDepth::Eight),
        ("gray_10", 10, BitDepth::Sixteen),
        ("gray_12", 12, BitDepth::Sixteen),
        ("gray_14", 14, BitDepth::Sixteen),
        ("gray_16_be_predictor", 16, BitDepth::Sixteen),
        ("rgb_12", 12, BitDepth::Sixteen),
        ("gray_uint32", 24, BitDepth::Float32),
        ("gray_float64", 24, BitDepth::Float32),
        ("rgb_float32_predictor_tiles", 24, BitDepth::Float32),
        ("rgb_float16_predictor_be", 11, BitDepth::Float32),
    ] {
        let data = read(name);
        let mut decoder = decoder(&data);
        assert_eq!(decoder.depth(), Some(depth), "{name}");
        let pixels = to_floats(decoder.decode().unwrap());
        let expected = if pixels.len() == gray.len() { &gray } else { &rgb };
        // half a step of the stored and of the decoded samples
        let step = 0.5 / (f64::from(1 << bits) - 1.0) + 0.5 / 255.0;
        let step = if bits < 8 { step } else { step - 0.5 / 255.0 + 1e-5 };
        assert_close(&pixels, expected, step as f32 + 1e-6, step as f32, name);
    }
    // each color has its own number of bits
    let pixels = to_floats(decode("rgb_565").1);
    assert_close(
        &pixels,
        &rgb,
        0.5 / 31.0 + 0.5 / 255.0 + 1e-6,
        0.01,
        "rgb_565",
    );
}

#[test]
fn samples_are_as_stored() {
    let gray = gray_photo();
    let samples = |name: &str| {
        let data = read(name);
        decoder(&data).decode_samples().unwrap()
    };
    let scaled = |max: f64| {
        gray.iter()
            .map(move |&v| (f64::from(v) / 255.0 * max).round())
    };
    assert_eq!(
        samples("gray_4"),
        TiffSamples::U8(scaled(15.0).map(|v| v as u8).collect())
    );
    assert_eq!(
        samples("gray_12"),
        TiffSamples::U16(scaled(4095.0).map(|v| v as u16).collect())
    );
    assert_eq!(
        samples("gray_int16"),
        TiffSamples::I16(
            gray.iter()
                .map(|&v| (i32::from(v) * 200 - 25000) as i16)
                .collect()
        )
    );
    assert_eq!(
        samples("gray_uint64"),
        TiffSamples::U64(gray.iter().map(|&v| u64::from(v) << 50).collect())
    );
    assert_eq!(
        samples("gray_float64"),
        TiffSamples::F64(gray.iter().map(|&v| f64::from(v) / 255.0).collect())
    );
    // palettes give their indices, and extra samples are there
    let TiffSamples::U8(indices) = samples("palette") else {
        panic!("expected bytes");
    };
    assert_eq!(indices.len(), WIDTH * HEIGHT);
    let TiffSamples::U8(all) = samples("rgb_infrared") else {
        panic!("expected bytes");
    };
    assert_eq!(all.len(), WIDTH * HEIGHT * 4);
    assert!(all.chunks_exact(4).any(|p| p[3] != 255));
}

#[test]
fn samples_without_a_depth_are_refused_by_decode() {
    for name in ["gray_int16", "gray_uint64"] {
        let data = read(name);
        let mut decoder = decoder(&data);
        assert_eq!(decoder.depth(), None);
        assert_eq!(decoder.output_buffer_size(), None);
        assert!(matches!(
            decoder.decode(),
            Err(TiffDecoderErrors::UnsupportedSamples(..))
        ));
    }
}

#[test]
fn colors_are_converted() {
    let rgb: Vec<f32> = photo().iter().map(|&v| f32::from(v) / 255.0).collect();
    for (name, photometric, max, mean) in [
        ("palette", Photometric::Palette, 0.2, 0.02),
        ("palette_4", Photometric::Palette, 0.5, 0.06),
        ("lab", Photometric::CieLab, 0.03, 0.003),
        ("ycbcr_22", Photometric::YCbCr, 0.5, 0.03),
        ("ycbcr_41", Photometric::YCbCr, 0.5, 0.03),
    ] {
        let data = read(name);
        let mut decoder = decoder(&data);
        assert_eq!(decoder.info().unwrap().photometric, photometric);
        assert_eq!(decoder.colorspace(), Some(ColorSpace::RGB));
        assert_close(&to_floats(decoder.decode().unwrap()), &rgb, max, mean, name);
    }
    let cmyk = decode_u8("cmyk", ColorSpace::CMYK);
    for (p, e) in cmyk.chunks_exact(4).zip(photo().chunks_exact(3)) {
        assert_eq!(
            [255 - p[0], 255 - p[1], 255 - p[2], p[3]],
            [e[0], e[1], e[2], 0]
        );
    }
}

#[cfg(feature = "jpeg")]
#[test]
fn jpegs_decode() {
    let rgb: Vec<f32> = photo().iter().map(|&v| f32::from(v) / 255.0).collect();
    for name in [
        "jpeg_tiles_420",
        "jpeg_shared_tables",
        "jpeg_old_stream",
        "jpeg_old_tables",
    ] {
        let (colorspace, pixels) = decode(name);
        assert_eq!(colorspace, ColorSpace::RGB, "{name}");
        assert_close(&to_floats(pixels), &rgb, 0.3, 0.02, name);
    }
    let gray: Vec<f32> = gray_photo().iter().map(|&v| f32::from(v) / 255.0).collect();
    let pixels = decode_u8("jpeg_gray", ColorSpace::Luma);
    assert_close(
        &to_floats(DecodingResult::U8(pixels)),
        &gray,
        0.1,
        0.01,
        "jpeg_gray",
    );
    // the two old files hold the same JPEG
    let old = |name| decode_u8(name, ColorSpace::RGB);
    assert!(old("jpeg_old_stream") == old("jpeg_old_tables"));
}

/// Any part is the same as that part of the whole image
#[test]
fn regions_match_the_whole_image() {
    let names = [
        "rgb_none",
        "rgb_lzw_predictor",
        "rgb_deflate_predictor_tiles_be",
        "rgb_planar_tiles_big",
        "rgb_12",
        "rgb_565",
        "rgb_float32_predictor_tiles",
        "gray_2",
        "ycbcr_22",
        "ycbcr_41",
        "bilevel_g4",
        "palette",
    ];
    for name in names {
        let data = read(name);
        let mut decoder = decoder(&data);
        let (width, height) = decoder.dimensions().unwrap();
        let components = decoder.colorspace().unwrap().num_components();
        let all = to_floats(decoder.decode().unwrap());
        for (x, y, w, h) in [
            (0, 0, width, height),
            (0, 0, 1, 1),
            (width - 1, height - 1, 1, 1),
            (31, 15, 3, 34),
            (0, 20, width, 21),
            (33, 47, 60, 14),
        ] {
            let region = Region {
                x,
                y,
                width: w,
                height: h,
            };
            let part = to_floats(decoder.decode_region(region).unwrap());
            let expected: Vec<f32> = (y..y + h)
                .flat_map(|y| &all[(y * width + x) * components..][..w * components])
                .copied()
                .collect();
            assert!(part == expected, "{name} {region:?}");
        }
        for (x, y, w, h) in [
            (0, 0, 0, 1),
            (1, 0, width, 1),
            (0, height, 1, 1),
            (usize::MAX, 0, 2, 1),
        ] {
            let region = Region {
                x,
                y,
                width: w,
                height: h,
            };
            assert!(matches!(
                decoder.decode_region(region),
                Err(TiffDecoderErrors::InvalidRegion)
            ));
        }
    }
}

/// The rows of `region`, read at most `rows` at a time, one after the other
fn decode_rows<T: ZByteReaderTrait>(
    decoder: &mut TiffDecoder<T>, region: Region, rows: usize
) -> Result<Vec<f32>, TiffDecoderErrors> {
    let components = decoder.colorspace().unwrap().num_components();
    let depth = decoder.depth().unwrap();
    let mut session = decoder.scanline_output(region)?;
    let row_bytes = session.output_row_bytes();
    assert_eq!(row_bytes, region.width * components * depth.size_of());
    assert_eq!(session.output_height(), region.height);
    // no room is not an error, room for less than a row is, and neither
    // reads anything
    assert_eq!(session.read_scanlines(&mut []).unwrap(), 0);
    if row_bytes > 1 {
        let short = session.read_scanlines(&mut vec![0; row_bytes - 1]);
        let expected = TiffDecoderErrors::TooSmallSize(row_bytes, row_bytes - 1);
        assert_eq!(format!("{:?}", short.unwrap_err()), format!("{expected:?}"));
    }
    assert_eq!(session.output_scanline(), 0);
    // a part of a row at the end is left alone
    let mut out = vec![0xA5_u8; rows * row_bytes + row_bytes / 2];
    let mut all = Vec::new();
    loop {
        let before = session.output_scanline();
        let read = session.read_scanlines(&mut out)?;
        assert_eq!(session.output_scanline(), before + read);
        assert_eq!(read, rows.min(region.height - before));
        assert!(out[rows * row_bytes..].iter().all(|&byte| byte == 0xA5));
        if read == 0 {
            break;
        }
        let bytes = &out[..read * row_bytes];
        all.extend(to_floats(match depth {
            BitDepth::Eight => DecodingResult::U8(bytes.to_vec()),
            BitDepth::Sixteen => DecodingResult::U16(
                bytes
                    .chunks_exact(2)
                    .map(|b| u16::from_ne_bytes([b[0], b[1]]))
                    .collect()
            ),
            _ => DecodingResult::F32(
                bytes
                    .chunks_exact(4)
                    .map(|b| f32::from_ne_bytes([b[0], b[1], b[2], b[3]]))
                    .collect()
            )
        }));
    }
    assert_eq!(session.output_scanline(), region.height);
    Ok(all)
}

/// Rows from strips that are decompressed in parts and from ones that are not
#[test]
fn rows_match_the_region() {
    let names = [
        "rgb_none",
        "rgb_lzw_predictor",
        "rgb_deflate_predictor_tiles_be",
        "rgb_planar_tiles_big",
        "rgb_12",
        "rgb_float32_predictor_tiles",
        "gray_2",
        "gray_sparse",
        "ycbcr_22",
        "bilevel_g4",
        "palette"
    ];
    for name in names {
        let data = read(name);
        let mut decoder = decoder(&data);
        let (width, height) = decoder.dimensions().unwrap();
        for (x, y, w, h) in [(0, 0, width, height), (31, 15, 3, 34), (0, 20, width, 21)] {
            let region = Region {
                x,
                y,
                width: w,
                height: h
            };
            let expected = to_floats(decoder.decode_region(region).unwrap());
            for rows in [1, 7, 1000] {
                let found = decode_rows(&mut decoder, region, rows).unwrap();
                assert!(found == expected, "{name} {region:?} by {rows} rows");
            }
        }
    }
}

/// One strip many times larger than the window of Deflate, in all depths and
/// with matches from far back
#[test]
fn rows_of_one_large_strip() {
    use tiff::encoder::colortype::{ColorType, RGB32Float, RGB16, RGB8};
    use tiff::encoder::{Compression, DeflateLevel, Predictor, TiffEncoder, TiffValue};

    const SIZE: (usize, usize) = (400, 600);

    /// Returns whether strict mode refuses the file after damage to its strip
    fn check<C: ColorType>(
        samples: &[C::Inner], compression: Compression, predictor: Predictor
    ) -> bool
    where
        [C::Inner]: TiffValue
    {
        let (width, height) = SIZE;
        let mut data = std::io::Cursor::new(Vec::new());
        let mut encoder = TiffEncoder::new(&mut data)
            .unwrap()
            .with_compression(compression)
            .with_predictor(predictor);
        let mut image = encoder.new_image::<C>(width as u32, height as u32).unwrap();
        image.rows_per_strip(height as u32).unwrap();
        image.write_data(samples).unwrap();
        let data = data.into_inner();

        let strict = DecoderOptions::default().set_strict_mode(true);
        let page = Region {
            x: 0,
            y: 0,
            width,
            height
        };
        let mut decoder = TiffDecoder::new_with_options(ZCursor::new(&data[..]), strict);
        let expected = to_floats(decoder.decode().unwrap());
        // 150 rows are several windows, so most of them are decompressed right to
        // their place, in every one of the four parts
        for rows in [1, 16, 150, 599, 600] {
            assert!(decode_rows(&mut decoder, page, rows).unwrap() == expected);
        }
        // the strip goes on after the rows that are asked for
        let top = Region { height: 100, ..page };
        let top_samples = expected.len() / height * top.height;
        assert!(decode_rows(&mut decoder, top, 16).unwrap() == expected[..top_samples]);
        // a file that is not in memory
        let file = std::io::BufReader::new(std::io::Cursor::new(&data[..]));
        let mut buffered = TiffDecoder::new_with_options(file, strict);
        buffered.decode_headers().unwrap();
        for rows in [16, 150] {
            assert!(decode_rows(&mut buffered, page, rows).unwrap() == expected);
        }

        let offset = decoder.tag(tags::STRIP_OFFSETS).unwrap().unwrap();
        let count = decoder.tag(tags::STRIP_BYTE_COUNTS).unwrap().unwrap();
        let start = offset.to_u64s().unwrap()[0] as usize;
        let length = count.to_u64s().unwrap()[0] as usize;
        let mut damaged = data;

        if matches!(compression, Compression::Deflate(_)) {
            // the checksum after the data is wrong: found only in strict mode,
            // and only by reading to the end of the strip
            damaged[start + length - 1] ^= 1;
            let mut decoder = TiffDecoder::new_with_options(ZCursor::new(&damaged[..]), strict);
            assert!(matches!(decoder.decode(), Err(TiffDecoderErrors::Corrupt(_))));
            for rows in [1, 16, 150, 600] {
                let found = decode_rows(&mut decoder, page, rows);
                assert!(matches!(found, Err(TiffDecoderErrors::Corrupt(_))));
            }
            assert!(decode_rows(&mut decoder, top, 16).unwrap() == expected[..top_samples]);
            decoder.set_options(DecoderOptions::default());
            for rows in [16, 150] {
                assert!(decode_rows(&mut decoder, page, rows).unwrap() == expected);
            }
            damaged[start + length - 1] ^= 1;
        }

        // the same file, with half of the strip lost
        damaged[start + length / 2..start + length].fill(0xFF);
        let mut decoder = TiffDecoder::new_with_options(ZCursor::new(&damaged[..]), strict);
        decoder.decode_headers().unwrap();
        // damaged data can be valid by chance
        let is_refused = decoder.decode().is_err();
        for rows in [16, 150] {
            assert_eq!(decode_rows(&mut decoder, page, rows).is_err(), is_refused);
        }
        decoder.set_options(DecoderOptions::default());
        let expected = to_floats(decoder.decode().unwrap());
        for rows in [16, 150] {
            let found = decode_rows(&mut decoder, page, rows).unwrap();
            // not equal as numbers where the damage makes NaNs
            assert!(found
                .iter()
                .zip(&expected)
                .all(|(a, b)| a.to_bits() == b.to_bits()));
        }
        is_refused
    }

    let count = SIZE.0 * SIZE.1 * 3;
    // repeats with a distance close to the largest one there can be
    let values = |i: usize| ((i % 32_000) * (i % 32_000) / 7) as u32;
    let bytes: Vec<u8> = (0..count).map(|i| values(i) as u8).collect();
    let words: Vec<u16> = (0..count).map(|i| values(i) as u16).collect();
    let floats: Vec<f32> = (0..count)
        .map(|i| (values(i) as u16) as f32 / 65535.0)
        .collect();
    let mut refused = 0;
    for compression in [
        Compression::Uncompressed,
        Compression::Lzw,
        Compression::Deflate(DeflateLevel::Fast),
        Compression::Deflate(DeflateLevel::Best)
    ] {
        for predictor in [Predictor::None, Predictor::Horizontal] {
            refused += usize::from(check::<RGB8>(&bytes, compression, predictor));
            refused += usize::from(check::<RGB16>(&words, compression, predictor));
        }
        refused += usize::from(check::<RGB32Float>(&floats, compression, Predictor::None));
    }
    assert!(refused > 0, "no damage was found");
}

/// Rows that are not read are not decoded, and the next session starts over
#[test]
fn rows_can_be_stopped() {
    for name in ["rgb_none", "rgb_lzw_predictor", "rgb_packbits"] {
        let data = read(name);
        let mut decoder = decoder(&data);
        let (width, height) = decoder.dimensions().unwrap();
        let page = Region {
            x: 0,
            y: 0,
            width,
            height
        };
        let expected = to_floats(decoder.decode().unwrap());
        let mut session = decoder.scanline_output(page).unwrap();
        let mut out = vec![0; 5 * session.output_row_bytes()];
        assert_eq!(session.read_scanlines(&mut out).unwrap(), 5);
        assert_eq!(session.read_scanlines(&mut []).unwrap(), 0);
        assert_eq!(session.output_scanline(), 5);
        assert!(decode_rows(&mut decoder, page, 7).unwrap() == expected, "{name}");
    }
}

#[test]
fn pages_can_be_selected_in_any_order() {
    let data = read("pages");
    let mut decoder = decoder(&data);
    assert_eq!(decoder.num_pages(), 3);
    let sizes = [(97, 61), (40, 30), (301, 97)];
    for page in [2, 0, 1, 1, 0] {
        decoder.select_page(page).unwrap();
        assert_eq!(decoder.dimensions(), Some(sizes[page]));
        let pixels = decoder.decode().unwrap().u8().unwrap();
        match page {
            0 => assert!(pixels == photo()),
            2 => assert!(pixels == decode_u8("bilevel_none", ColorSpace::Luma)),
            _ => assert_eq!(pixels.len(), 1200),
        }
    }
    assert!(matches!(
        decoder.select_page(3),
        Err(TiffDecoderErrors::NoSuchPage(3, 3))
    ));
}

#[test]
fn every_way_to_decode_gives_the_same() {
    for name in ["rgb_lzw_predictor", "rgb_12", "rgb_float32_predictor_tiles"] {
        let data = read(name);
        let mut first = TiffDecoder::new(ZCursor::new(&data[..]));
        // without reading the headers before
        let expected = match first.decode().unwrap() {
            DecodingResult::U8(v) => v,
            DecodingResult::U16(v) => v.iter().flat_map(|v| v.to_ne_bytes()).collect(),
            DecodingResult::F32(v) => v.iter().flat_map(|v| v.to_ne_bytes()).collect(),
            _ => unreachable!(),
        };
        let size = first.output_buffer_size().unwrap();
        assert_eq!(size, expected.len());
        // a buffer can be too large, but not too small
        let mut out = vec![7; size + 10];
        first.decode_into(&mut out).unwrap();
        assert!(out[..size] == expected && out[size..] == [7; 10]);
        assert!(matches!(
            first.decode_into(&mut out[..size - 1]),
            Err(TiffDecoderErrors::TooSmallSize(..))
        ));
    }
}

/// Enough strips for threads to be used
#[test]
fn threads_do_not_change_the_result() {
    use zune_core::options::EncoderOptions;
    let (width, height) = (700, 900);
    let pixels: Vec<u8> = (0..width * height * 3)
        .map(|i| (i * i / 700) as u8)
        .collect();
    let options = EncoderOptions::new(width, height, ColorSpace::RGB, BitDepth::Eight);
    let mut data = Vec::new();
    zune_tiff::TiffEncoder::new(&pixels, options)
        .encode(&mut data)
        .unwrap();
    for threads in [1, 2, 5] {
        let options = DecoderOptions::default().set_num_threads(threads);
        let mut decoder = TiffDecoder::new_with_options(ZCursor::new(&data), options);
        assert!(decoder.decode().unwrap().u8().unwrap() == pixels);
    }
}

#[test]
fn missing_strips_are_black() {
    let pixels = decode_u8("gray_sparse", ColorSpace::Luma);
    let gray = gray_photo();
    let strip = 20 * WIDTH;
    assert!(pixels[..strip] == gray[..strip]);
    assert!(pixels[strip..strip * 2].iter().all(|&v| v == 0));
    assert!(pixels[strip * 2..] == gray[strip * 2..]);
}

#[test]
fn damaged_files_decode_as_far_as_they_go() {
    let strict = DecoderOptions::default().set_strict_mode(true);
    // libtiff writes the directory last, so cut inside the image instead
    let mut data = read("rgb_lzw_predictor");
    let location = {
        let mut decoder = decoder(&data);
        let offsets = decoder.tag(tags::STRIP_OFFSETS).unwrap().unwrap();
        let offsets = offsets.to_u64s().unwrap();
        offsets[offsets.len() - 1] as usize
    };
    let end = location + 400;
    data[location + 200..end].fill(0xFF);
    let expected = photo();
    let pixels = decoder(&data).decode().unwrap().u8().unwrap();
    assert_eq!(pixels.len(), expected.len());
    assert!(pixels != expected);
    assert!(pixels[..WIDTH * 3] == expected[..WIDTH * 3]);
    let mut decoder = TiffDecoder::new_with_options(ZCursor::new(&data), strict);
    assert!(matches!(
        decoder.decode(),
        Err(TiffDecoderErrors::Corrupt(_) | TiffDecoderErrors::Truncated)
    ));
}

#[test]
fn wrong_checksums_of_deflate_data_are_found() {
    let strict = DecoderOptions::default().set_strict_mode(true);
    // the last byte of the last tile, which still inflates
    let mut data = read("rgb_deflate_predictor_tiles_be");
    let end = {
        let mut decoder = decoder(&data);
        let mut last = |tag| {
            let values: TagValue = decoder.tag(tag).unwrap().unwrap();
            *values.to_u64s().unwrap().last().unwrap() as usize
        };
        last(tags::TILE_OFFSETS) + last(tags::TILE_BYTE_COUNTS)
    };
    data[end - 1] ^= 1;
    assert!(decoder(&data).decode().unwrap().u8().unwrap() == photo());
    let mut decoder = TiffDecoder::new_with_options(ZCursor::new(&data), strict);
    assert!(matches!(
        decoder.decode(),
        Err(TiffDecoderErrors::Corrupt(_))
    ));
}

#[test]
fn not_a_tiff() {
    for data in [
        &b""[..],
        b"II",
        b"II*",
        b"RIFF1234WEBP",
        b"II\x2B\0\x04\0\0\0\x10",
    ] {
        let mut decoder = TiffDecoder::new(ZCursor::new(data));
        assert!(decoder.decode_headers().is_err());
        assert!(decoder.decode().is_err());
        assert_eq!(decoder.dimensions(), None);
    }
}

#[test]
fn limits_are_respected() {
    let data = read("rgb_none");
    let options = DecoderOptions::default().set_max_width(96);
    let mut decoder = TiffDecoder::new_with_options(ZCursor::new(&data), options);
    assert!(matches!(
        decoder.decode_headers(),
        Err(TiffDecoderErrors::TooLargeDimensions("width", 96, 97))
    ));
}

/// A directory that points to itself
#[test]
fn loops_of_pages_end() {
    let mut data = read("gray_missing_tags");
    let start = u32::from_le_bytes(data[4..8].try_into().unwrap());
    let count = u16::from_le_bytes(data[start as usize..][..2].try_into().unwrap());
    let next = start as usize + 2 + usize::from(count) * 12;
    data[next..next + 4].copy_from_slice(&start.to_le_bytes());
    assert_eq!(decoder(&data).num_pages(), 1);
}

#[test]
fn tags_can_be_read() {
    let data = read("rgb_planar_tiles_big");
    let mut decoder = decoder(&data);
    let info = decoder.info().unwrap().clone();
    assert!(info.planar && info.chunks.tiled);
    assert_eq!(
        (info.chunks.across, info.chunks.down, info.chunks.planes),
        (4, 2, 3)
    );
    assert_eq!(info.compression, Compression::None);
    assert_eq!(
        decoder.tag(tags::TILE_WIDTH).unwrap().unwrap().to_u64s(),
        Some(vec![32])
    );
    assert_eq!(decoder.tag(tags::EXIF_IFD).unwrap(), None);
    assert!(decoder.tag_numbers().any(|tag| tag == tags::TILE_OFFSETS));
    // the raw data of the first tile is its first plane
    let tile = decoder.read_raw_chunk(0).unwrap();
    assert_eq!(tile.len(), 32 * 32);
    assert_eq!(tile[0], photo()[0]);
    assert!(decoder.read_raw_chunk(info.chunks.count()).is_err());
    // both resolutions are fractions
    let data = read("rgb_none");
    let mut decoder = self::decoder(&data);
    if let Some(value) = decoder.tag(tags::X_RESOLUTION).unwrap() {
        assert!(matches!(value, TagValue::Rational(_)));
    }
}

/// The compression is not supported, everything else still works
#[test]
fn unknown_compressions_give_their_data() {
    let mut data = read("gray_missing_tags");
    let start = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
    let count = usize::from(u16::from_le_bytes(data[start..][..2].try_into().unwrap()));
    let entry = (0..count)
        .map(|i| start + 2 + i * 12)
        .find(|&at| data[at..at + 2] == tags::COMPRESSION.to_le_bytes())
        .unwrap();
    data[entry + 8..entry + 10].copy_from_slice(&50000_u16.to_le_bytes());
    let mut decoder = decoder(&data);
    assert_eq!(decoder.dimensions(), Some((WIDTH, HEIGHT)));
    assert!(matches!(
        decoder.decode(),
        Err(TiffDecoderErrors::UnsupportedCompression(Compression::Zstd))
    ));
    assert_eq!(decoder.read_raw_chunk(0).unwrap()[..10], gray_photo()[..10]);
}

#[test]
fn planes_have_the_components_of_the_pixels() {
    let mut planar = 0;
    let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-images/tiff");
    for file in std::fs::read_dir(directory).unwrap() {
        let path = file.unwrap().path();
        let data = std::fs::read(&path).unwrap();
        let mut decoder = TiffDecoder::new(ZCursor::new(&data[..]));
        if decoder.decode_headers().is_err() {
            continue;
        }
        let Ok(pixels) = decoder.decode() else {
            continue;
        };
        let pixels: Vec<u8> = match pixels {
            DecodingResult::U8(v) => v,
            DecodingResult::U16(v) => v.iter().flat_map(|v| v.to_ne_bytes()).collect(),
            DecodingResult::F32(v) => v.iter().flat_map(|v| v.to_ne_bytes()).collect(),
            _ => unreachable!(),
        };
        planar += usize::from(decoder.info().unwrap().planar);
        let components = decoder.colorspace().unwrap().num_components();
        let sample = decoder.depth().unwrap().size_of();
        let size = pixels.len() / components;

        // everything is written, also where the file has nothing
        let mut buffers = vec![vec![0xAA_u8; size]; components];
        let mut planes: Vec<&mut [u8]> = buffers.iter_mut().map(|v| &mut v[..]).collect();
        decoder.decode_planes_into(&mut planes).unwrap();
        for (component, buffer) in buffers.iter().enumerate() {
            let expected = pixels
                .chunks_exact(components * sample)
                .flat_map(|pixel| &pixel[component * sample..][..sample]);
            assert!(buffer.iter().eq(expected), "{path:?}, {component}");
        }
    }
    assert!(planar >= 2);
}

#[test]
fn planes_must_fit() {
    let data = read("rgb_planar_lzw");
    let mut decoder = decoder(&data);
    let mut buffers = vec![vec![0_u8; WIDTH * HEIGHT]; 3];
    buffers[1].pop();
    let mut planes: Vec<&mut [u8]> = buffers.iter_mut().map(|v| &mut v[..]).collect();
    assert!(matches!(
        decoder.decode_planes_into(&mut planes),
        Err(TiffDecoderErrors::TooSmallSize(..))
    ));
    assert!(decoder.decode_planes_into(&mut planes[..2]).is_err());
}

#[test]
fn floats_of_different_sizes_are_refused() {
    let mut data = read("rgb_565");
    // the first is not a size floats have
    let bytes = |v: [u16; 3]| v.map(u16::to_le_bytes).concat();
    let at = data.windows(6).position(|v| v == bytes([5, 6, 5])).unwrap();
    data[at..at + 6].copy_from_slice(&bytes([5, 16, 16]));
    // the last tag becomes SampleFormat, with floats
    let entry = [tags::STRIP_BYTE_COUNTS, 4, 1, 0].map(u16::to_le_bytes);
    let at = data.windows(8).rposition(|v| v == entry.concat()).unwrap();
    let entry = [tags::SAMPLE_FORMAT, 3, 1, 0, 3, 0].map(u16::to_le_bytes);
    data[at..at + 12].copy_from_slice(&entry.concat());

    let mut decoder = decoder(&data);
    assert_eq!(
        decoder.info().unwrap().sample_format,
        zune_tiff::SampleFormat::Float
    );
    assert!(decoder.decode().is_err());
    assert!(decoder.decode_samples().is_err());
}
