/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! GIF decoding: every frame of each file, composited to the full image.
//!
//! - zune-gif draws each frame onto one canvas it reuses.
//! - stb_image (C, v2.34): its public API, which returns every frame in one
//!   buffer, and its internal frame loop, which keeps one canvas like zune-gif.
//! - image-rs composites every frame into a new RGBA buffer.
//! - The gif crate decodes each frame's palette indices without compositing,
//!   so it does less work than the others: a lower bound, not a like for like.

use std::fs::read;
use std::hint::black_box;
use std::io::Cursor;
use std::time::Duration;

use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use image::AnimationDecoder;
use zune_benches::{sample_path, stb_gif};
use zune_gif::zune_core::bytestream::ZCursor;
use zune_gif::GifDecoder;

fn decode_zune(data: &[u8]) -> usize {
    let mut decoder = GifDecoder::new(ZCursor::new(data));
    decoder.decode_headers().unwrap();
    let mut canvas = vec![0; decoder.output_buffer_size().unwrap()];
    let mut frames = 0;
    while decoder.more_frames() {
        decoder.decode_into(&mut canvas).unwrap();
        frames += 1;
    }
    frames + usize::from(canvas[canvas.len() / 2])
}

fn decode_image_rs(data: &[u8]) -> usize {
    let decoder = image::codecs::gif::GifDecoder::new(Cursor::new(data)).unwrap();
    decoder
        .into_frames()
        .map(|f| f.unwrap().buffer().len())
        .sum()
}

fn decode_gif_indexed(data: &[u8]) -> usize {
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::Indexed);
    options.set_memory_limit(gif::MemoryLimit::Unlimited);
    let mut decoder = options.read_info(data).unwrap();
    let mut n = 0;
    while let Some(frame) = decoder.read_next_frame().unwrap() {
        n += frame.buffer.len();
    }
    n
}

fn bench_file(c: &mut Criterion, file: &str, name: &str) {
    let data = read(sample_path().join("test-images/gif").join(file)).unwrap();

    let mut group = c.benchmark_group(name);
    group.throughput(Throughput::Bytes(data.len() as u64));

    group.bench_function("zune-gif", |b| b.iter(|| black_box(decode_zune(&data))));
    group.bench_function("stb_image (all frames)", |b| {
        b.iter(|| black_box(stb_gif::decode_all_frames(&data)))
    });
    group.bench_function("stb_image (frame loop)", |b| {
        b.iter(|| black_box(stb_gif::decode_frame_loop(&data)))
    });
    group.bench_function("image-rs/gif", |b| {
        b.iter(|| black_box(decode_image_rs(&data)))
    });
    group.bench_function("gif (indices only)", |b| {
        b.iter(|| black_box(decode_gif_indexed(&data)))
    });
    group.finish();
}

fn decode_photo(c: &mut Criterion) {
    bench_file(c, "photo_dither_640x457.gif", "gif: decode photo 640x457, dithered");
}

fn decode_interlaced(c: &mut Criterion) {
    bench_file(c, "photo_interlaced_640x457.gif", "gif: decode photo 640x457, interlaced");
}

fn decode_screen(c: &mut Criterion) {
    bench_file(c, "screen_800x450.gif", "gif: decode screen content 800x450");
}

fn decode_sprite(c: &mut Criterion) {
    bench_file(
        c,
        "anim_sprite_240x240_60f.gif",
        "gif: decode animation 240x240, 60 partial frames",
    );
}

fn decode_pan(c: &mut Criterion) {
    bench_file(
        c,
        "anim_pan_200x120_30f.gif",
        "gif: decode animation 200x120, 30 frames with own palettes",
    );
}

fn decode_tiny(c: &mut Criterion) {
    bench_file(
        c,
        "anim_tiny_64x64_120f.gif",
        "gif: decode animation 64x64, 120 frames",
    );
}

criterion_group!(name=benches;
  config={
    let c = Criterion::default();
    c.measurement_time(Duration::from_secs(5))
  };
  targets=decode_photo,decode_interlaced,decode_screen,decode_sprite,decode_pan,decode_tiny
);

criterion_main!(benches);
