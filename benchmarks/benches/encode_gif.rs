/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! GIF encoding, zune-gif against the gif crate (which image-rs uses).
//!
//! - A true color photo, reduced to 256 colors: zune-gif with median cut and
//!   k-means, the gif crate with NeuQuant at its default speed of 10.
//! - A photo that already has 256 colors, which both store exactly.
//! - A 60 frame animation given as whole frames: zune-gif stores only what
//!   changed in each, the gif crate stores every frame whole.
//!
//! The file size and quality of each are printed before the timings.

use std::fs::read;
use std::hint::black_box;
use std::time::Duration;

use criterion::{criterion_group, criterion_main, Criterion, Throughput};
use zune_benches::sample_path;
use zune_gif::zune_core::bit_depth::BitDepth;
use zune_gif::zune_core::bytestream::ZCursor;
use zune_gif::zune_core::colorspace::ColorSpace;
use zune_gif::zune_core::options::EncoderOptions;
use zune_gif::{GifDecoder, GifEncoder};

/// RGB frames and their size
struct Frames {
    width:  usize,
    height: usize,
    frames: Vec<Vec<u8>>,
}

fn gif_frames(file: &str) -> Frames {
    let data = read(sample_path().join("test-images/gif").join(file)).unwrap();
    let mut decoder = GifDecoder::new(ZCursor::new(&data));
    decoder.decode_headers().unwrap();
    assert_eq!(decoder.colorspace(), ColorSpace::RGB);
    let (width, height) = decoder.dimensions().unwrap();
    let mut canvas = vec![0; decoder.output_buffer_size().unwrap()];
    let mut frames = Vec::new();
    while decoder.more_frames() {
        decoder.decode_into(&mut canvas).unwrap();
        frames.push(canvas.clone());
    }
    Frames { width, height, frames }
}

fn jpeg_frame(file: &str) -> Frames {
    let data = read(sample_path().join("test-images/jpeg").join(file)).unwrap();
    let mut decoder = zune_jpeg::JpegDecoder::new(ZCursor::new(&data));
    let pixels = decoder.decode().unwrap();
    let (width, height) = decoder.dimensions().unwrap();
    Frames { width, height, frames: vec![pixels] }
}

fn encode_zune(input: &Frames) -> Vec<u8> {
    let options = EncoderOptions::new(input.width, input.height, ColorSpace::RGB, BitDepth::Eight);
    let mut encoder = GifEncoder::new(&input.frames[0], options);
    if input.frames.len() > 1 {
        encoder.set_animation(0, 4);
        for frame in &input.frames[1..] {
            encoder.add_frame(frame, 4);
        }
    }
    let mut out = Vec::new();
    encoder.encode(&mut out).unwrap();
    out
}

fn encode_gif_crate(input: &Frames) -> Vec<u8> {
    let (w, h) = (input.width as u16, input.height as u16);
    let mut out = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut out, w, h, &[]).unwrap();
        if input.frames.len() > 1 {
            encoder.set_repeat(gif::Repeat::Infinite).unwrap();
        }
        for pixels in &input.frames {
            let mut frame = gif::Frame::from_rgb_speed(w, h, pixels, 10);
            frame.delay = 4;
            encoder.write_frame(&frame).unwrap();
        }
    }
    out
}

/// Size and PSNR of the frames an encoder wrote
fn report(name: &str, input: &Frames, encoded: &[u8]) {
    let decoded = gif_frames_from(encoded);
    let (mut err, mut n) = (0.0, 0.0);
    for (a, b) in input.frames.iter().zip(&decoded) {
        for (x, y) in a.iter().zip(b) {
            err += (f64::from(*x) - f64::from(*y)).powi(2);
            n += 1.0;
        }
    }
    let psnr = if err == 0.0 {
        f64::INFINITY
    } else {
        10.0 * (255.0_f64.powi(2) / (err / n)).log10()
    };
    eprintln!("  {name:<10} {:>9} bytes, PSNR {psnr:.2} dB", encoded.len());
}

fn gif_frames_from(data: &[u8]) -> Vec<Vec<u8>> {
    let mut decoder = GifDecoder::new(ZCursor::new(data));
    decoder.decode_headers().unwrap();
    let mut canvas = vec![0; decoder.output_buffer_size().unwrap()];
    let mut frames = Vec::new();
    while decoder.more_frames() {
        decoder.decode_into(&mut canvas).unwrap();
        // compare as RGB
        frames.push(match decoder.colorspace() {
            ColorSpace::RGBA => canvas.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect(),
            _ => canvas.clone(),
        });
    }
    frames
}

fn bench(c: &mut Criterion, input: &Frames, name: &str) {
    let bytes: usize = input.frames.iter().map(Vec::len).sum();
    eprintln!("{name}:");
    report("zune-gif", input, &encode_zune(input));
    report("gif", input, &encode_gif_crate(input));

    let mut group = c.benchmark_group(name);
    group.throughput(Throughput::Bytes(bytes as u64));
    group.bench_function("zune-gif", |b| b.iter(|| black_box(encode_zune(input))));
    group.bench_function("gif", |b| b.iter(|| black_box(encode_gif_crate(input))));
    group.finish();
}

fn encode_true_color(c: &mut Criterion) {
    bench(c, &jpeg_frame("fox410.jpg"), "gif: encode true color photo 605x806");
}

fn encode_palette_photo(c: &mut Criterion) {
    bench(
        c,
        &gif_frames("photo_dither_640x457.gif"),
        "gif: encode 256 color photo 640x457",
    );
}

fn encode_animation(c: &mut Criterion) {
    bench(
        c,
        &gif_frames("anim_sprite_240x240_60f.gif"),
        "gif: encode animation 240x240, 60 frames",
    );
}

criterion_group!(name=benches;
  config={
    let c = Criterion::default();
    c.measurement_time(Duration::from_secs(5)).sample_size(20)
  };
  targets=encode_true_color,encode_palette_photo,encode_animation
);

criterion_main!(benches);
