/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Compression speed. The inputs are the decompressed contents of the zlib
//! samples used by `decode_inflate`: English text, and filtered PNG image data.
//!
//! Each library is run at levels 1, 6 and 9 where it has them. fdeflate has a
//! single PNG-tuned mode.

use std::fs::read;
use std::hint::black_box;
use std::io::Write;
use std::time::Duration;

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion, Throughput};
use zune_benches::sample_path;
use zune_inflate::{DeflateDecoder, DeflateEncoder, DeflateEncodingOptions};

fn encode_zune(data: &[u8], level: u8) -> Vec<u8> {
    let options = DeflateEncodingOptions::default().set_level(level);
    DeflateEncoder::new_with_options(data, options).encode_zlib()
}

fn encode_libdeflate(data: &[u8], level: i32) -> Vec<u8> {
    let mut compressor =
        libdeflater::Compressor::new(libdeflater::CompressionLvl::new(level).unwrap());
    let mut out = vec![0; compressor.zlib_compress_bound(data.len())];
    let len = compressor.zlib_compress(data, &mut out).unwrap();
    out.truncate(len);
    out
}

fn encode_flate2(data: &[u8], level: u32) -> Vec<u8> {
    let mut encoder =
        flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::new(level));
    encoder.write_all(data).unwrap();
    encoder.finish().unwrap()
}

fn encode_fdeflate(data: &[u8]) -> Vec<u8> {
    fdeflate::compress_to_vec(data)
}

/// Decompress a zlib sample to get the input to compress.
fn sample(name: &str) -> Vec<u8> {
    let path = sample_path().join("test-images/inflate/zlib").join(name);
    let compressed = read(path).unwrap();
    DeflateDecoder::new(&compressed).decode_zlib().unwrap()
}

fn bench_input(c: &mut Criterion, group_name: &str, data: &[u8]) {
    let mut group = c.benchmark_group(group_name);
    group.throughput(Throughput::Bytes(data.len() as u64));

    for level in [1_u8, 6, 9] {
        group.bench_with_input(BenchmarkId::new("zune-inflate", level), &level, |b, &level| {
            b.iter(|| black_box(encode_zune(data, level)))
        });
        group.bench_with_input(BenchmarkId::new("libdeflate", level), &level, |b, &level| {
            b.iter(|| black_box(encode_libdeflate(data, i32::from(level))))
        });
        group.bench_with_input(BenchmarkId::new("flate2", level), &level, |b, &level| {
            b.iter(|| black_box(encode_flate2(data, u32::from(level))))
        });
    }
    group.bench_function("fdeflate", |b| b.iter(|| black_box(encode_fdeflate(data))));
    group.finish();

    // Speed alone does not compare compressors, so print the sizes too.
    println!("{group_name}: compressed sizes of {} bytes", data.len());
    for level in [1_u8, 6, 9] {
        println!(
            "  level {level}: zune-inflate {}, libdeflate {}, flate2 {}",
            encode_zune(data, level).len(),
            encode_libdeflate(data, i32::from(level)).len(),
            encode_flate2(data, u32::from(level)).len()
        );
    }
    println!("  fdeflate: {}", encode_fdeflate(data).len());
}

fn encode_text(c: &mut Criterion) {
    let data = sample("enwiki_part.zlib");
    bench_input(c, "deflate: enwiki zlib encoding", &data);
}

fn encode_png(c: &mut Criterion) {
    let data = sample("png_artwork.zlib");
    bench_input(c, "deflate: zlib encoding-png data", &data);
}

criterion_group!(name=benches;
      config={
      let c = Criterion::default();
        c.measurement_time(Duration::from_secs(10))
      };
    targets=encode_png,encode_text);

criterion_main!(benches);
