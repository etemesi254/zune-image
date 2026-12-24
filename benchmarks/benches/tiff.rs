/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! TIFF decoding and encoding, zune-tiff on one and four threads and the tiff
//! crate.
//!
//! The files are made from a photo when the benchmark starts. They are read by
//! both crates, and hold samples that both give in the same form.

use std::cell::LazyCell;
use std::fs::read;
use std::hint::black_box;
use std::io::Cursor;
use std::time::Duration;

use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use zune_benches::sample_path;
use zune_jpeg::JpegDecoder;
use zune_tiff::zune_core::bytestream::ZCursor;
use zune_tiff::zune_core::colorspace::ColorSpace;
use zune_tiff::zune_core::options::{DecoderOptions, EncoderOptions};
use zune_tiff::{Compression, Region, TiffDecoder, TiffEncoder, TiffSamples};

struct Photo {
    width: usize,
    height: usize,
    samples: TiffSamples,
}

fn photo() -> Photo {
    let path = sample_path().join("test-images/jpeg/medium_no_samp_2500x1786.jpg");
    let data = read(path).unwrap();
    let mut decoder = JpegDecoder::new(ZCursor::new(&data));
    let pixels = decoder.decode().unwrap();
    let (width, height) = decoder.dimensions().unwrap();
    Photo {
        width,
        height,
        samples: TiffSamples::U8(pixels),
    }
}

fn encode(photo: &Photo, samples: &TiffSamples, compression: Compression, threads: u8) -> Vec<u8> {
    let mut encoder =
        TiffEncoder::new_with_samples(samples, photo.width, photo.height, ColorSpace::RGB);
    encoder.set_compression(compression);
    encoder.set_options(EncoderOptions::default().set_num_threads(threads));
    let mut out = Vec::new();
    encoder.encode(&mut out).unwrap();
    out
}

fn decode_zune(data: &[u8], threads: u8) -> TiffSamples {
    let options = DecoderOptions::default().set_num_threads(threads);
    let mut decoder = TiffDecoder::new_with_options(ZCursor::new(data), options);
    decoder.decode_samples().unwrap()
}

fn decode_reference(data: &[u8]) -> tiff::decoder::DecodingResult {
    let mut decoder = tiff::decoder::Decoder::new(Cursor::new(data)).unwrap();
    decoder.read_image().unwrap()
}

fn decode(c: &mut Criterion) {
    let photo = photo();
    let TiffSamples::U8(pixels) = &photo.samples else {
        unreachable!()
    };
    // low bits that differ, as photos with more bits have them
    let noise = |i: usize| (i * 7919 % 251) as u16;
    let sixteen = pixels
        .iter()
        .enumerate()
        .map(|(i, &v)| u16::from(v) << 8 | noise(i));
    let sixteen = TiffSamples::U16(sixteen.collect());
    let floats = TiffSamples::F32(pixels.iter().map(|&v| f32::from(v) / 255.0).collect());

    for (name, samples, compression) in [
        ("8 bit, uncompressed", &photo.samples, Compression::None),
        ("8 bit, LZW", &photo.samples, Compression::Lzw),
        ("8 bit, Deflate", &photo.samples, Compression::Deflate),
        ("16 bit, Deflate", &sixteen, Compression::Deflate),
        ("float, Deflate", &floats, Compression::Deflate),
    ] {
        let data = encode(&photo, samples, compression, 4);
        let mut group = c.benchmark_group(format!("tiff: decode photo 2500x1786, {name}"));
        group.throughput(Throughput::Bytes(samples.as_bytes().len() as u64));
        group.bench_function("zune-tiff, 1 thread", |b| {
            b.iter(|| black_box(decode_zune(&data, 1)))
        });
        group.bench_function("zune-tiff, 4 threads", |b| {
            b.iter(|| black_box(decode_zune(&data, 4)))
        });
        group.bench_function("tiff", |b| b.iter(|| black_box(decode_reference(&data))));
        group.finish();
    }
}

fn encode_reference(photo: &Photo, compression: tiff::encoder::Compression) -> Vec<u8> {
    let TiffSamples::U8(pixels) = &photo.samples else {
        unreachable!()
    };
    let mut out = Cursor::new(Vec::new());
    tiff::encoder::TiffEncoder::new(&mut out)
        .unwrap()
        .with_compression(compression)
        .with_predictor(tiff::encoder::Predictor::Horizontal)
        .write_image::<tiff::encoder::colortype::RGB8>(
            photo.width as u32,
            photo.height as u32,
            pixels,
        )
        .unwrap();
    out.into_inner()
}

fn encode_photo(c: &mut Criterion) {
    use tiff::encoder::{Compression as Reference, DeflateLevel};

    let photo = photo();
    for (name, compression, reference) in [
        ("LZW", Compression::Lzw, Reference::Lzw),
        (
            "Deflate",
            Compression::Deflate,
            Reference::Deflate(DeflateLevel::Balanced),
        ),
    ] {
        let mut group = c.benchmark_group(format!("tiff: encode photo 2500x1786, {name}"));
        group.throughput(Throughput::Bytes(photo.samples.as_bytes().len() as u64));
        group.bench_function("zune-tiff, 1 thread", |b| {
            b.iter(|| black_box(encode(&photo, &photo.samples, compression, 1)))
        });
        group.bench_function("zune-tiff, 4 threads", |b| {
            b.iter(|| black_box(encode(&photo, &photo.samples, compression, 4)))
        });
        group.bench_function("tiff", |b| {
            b.iter(|| black_box(encode_reference(&photo, reference)))
        });
        group.finish();
    }
}

/// The photo as one strip, which is read a few rows at a time
fn one_strip(photo: &Photo, compression: tiff::encoder::Compression) -> Vec<u8> {
    use tiff::encoder::{Compression as Reference, Predictor};

    let TiffSamples::U8(pixels) = &photo.samples else {
        unreachable!()
    };
    // zune-tiff reads a predictor only with a compression that has one, as
    // libtiff does, and the encoder would apply it to any
    let predictor = match compression {
        Reference::Uncompressed => Predictor::None,
        _ => Predictor::Horizontal,
    };
    let mut out = Cursor::new(Vec::new());
    let mut encoder = tiff::encoder::TiffEncoder::new(&mut out)
        .unwrap()
        .with_compression(compression)
        .with_predictor(predictor);
    let mut image = encoder
        .new_image::<tiff::encoder::colortype::RGB8>(photo.width as u32, photo.height as u32)
        .unwrap();
    image.rows_per_strip(photo.height as u32).unwrap();
    image.write_data(pixels).unwrap();
    drop(encoder);
    out.into_inner()
}

fn decode_rows(data: &[u8], rows: usize) -> u64 {
    let mut decoder = TiffDecoder::new(ZCursor::new(data));
    decoder.decode_headers().unwrap();
    let (width, height) = decoder.dimensions().unwrap();
    let page = Region {
        x: 0,
        y: 0,
        width,
        height,
    };
    let mut session = decoder.scanline_output(page).unwrap();
    let mut out = vec![0; rows * session.output_row_bytes()];
    let mut sum = 0;
    while session.read_scanlines(&mut out).unwrap() > 0 {
        sum += u64::from(out[0]);
    }
    sum
}

fn decode_strip(c: &mut Criterion) {
    use tiff::encoder::{Compression as Reference, DeflateLevel};

    let photo = photo();
    for (name, compression) in [
        ("uncompressed", Reference::Uncompressed),
        ("LZW", Reference::Lzw),
        ("Deflate", Reference::Deflate(DeflateLevel::Balanced)),
    ] {
        // made only if a benchmark of the group runs
        let data = LazyCell::new(|| one_strip(&photo, compression));
        let mut group = c.benchmark_group(format!("tiff: decode one strip 2500x1786, {name}"));
        group.throughput(Throughput::Bytes(photo.samples.as_bytes().len() as u64));
        group.bench_function("whole", |b| b.iter(|| black_box(decode_zune(&data, 1))));
        // rows that go through the buffer of the decoder, and that are
        // decompressed to where they are asked for
        for rows in [4, 256] {
            group.bench_function(format!("{rows} rows at a time"), |b| {
                b.iter(|| black_box(decode_rows(&data, rows)))
            });
        }
        group.finish();
    }
}

criterion_group!(
    name = benches;
    config = Criterion::default()
        .measurement_time(Duration::from_secs(3))
        .sample_size(10);
    targets = decode, decode_strip, encode_photo
);
criterion_main!(benches);
