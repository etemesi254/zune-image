/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Image processing in WebAssembly with the zune image libraries, through a
//! chainable API modelled on [sharp](https://sharp.pixelplumbing.com/). It
//! runs anywhere WebAssembly does: browsers, Web Workers, Node, Deno and Bun,
//! with no native dependencies.
//!
//! ```js
//! import init, { zune } from "zune-wasm";
//!
//! await init();
//! const input = new Uint8Array(await (await fetch("photo.jpg")).arrayBuffer());
//!
//! const { data, info } = await zune(input)
//!   .resize(320, 240, { fit: "cover" })
//!   .rotate(90)
//!   .webp()
//!   .toBuffer({ resolveWithObject: true });
//! ```
//!
//! Every operation is a zune_imageprocs operation. Where the API differs from
//! sharp's is listed in the README.
#![forbid(unsafe_code)]

use wasm_bindgen::prelude::*;

mod api;
mod color;
#[cfg(feature = "draw")]
mod draw;
mod extra;
mod geometry;
mod header;
mod input;
mod ops;
mod options;
mod output;
mod pipeline;

pub use crate::api::{zune_fn, Zune};
pub use crate::extra::{average, from_frames};
#[cfg(feature = "draw")]
pub use crate::draw::{add_font, clear_fonts, fonts, from_drawing};
/// With the `threads` feature, `initThreadPool(threads)` starts the Web Workers
/// that image operations run on. Call it once, after `init()`, before using the
/// library; until then operations run on the calling thread.
#[cfg(feature = "threads")]
pub use wasm_bindgen_rayon::init_thread_pool;

/// The number of threads image operations run on, like sharp's `concurrency()`:
/// the size of the pool `initThreadPool` started, or 1 in builds without the
/// `threads` feature.
#[wasm_bindgen]
pub fn concurrency() -> usize {
    #[cfg(feature = "threads")]
    return rayon::current_num_threads();
    #[cfg(not(feature = "threads"))]
    return 1;
}

#[wasm_bindgen(start)]
fn start() {
    #[cfg(feature = "console_error_panic_hook")]
    console_error_panic_hook::set_once();
}

/// The formats zune-wasm reads and writes:
/// `{ jpeg: { id, input: { buffer }, output: { buffer } }, ... }`
#[wasm_bindgen(
    unchecked_return_type = "Record<string, { id: string; input: { buffer: boolean }; output: { buffer: boolean } }>"
)]
pub fn formats() -> JsValue {
    use zune_image::codecs::ImageFormat;
    let object = js_sys::Object::new();
    for format in [
        ImageFormat::JPEG,
        ImageFormat::PNG,
        ImageFormat::GIF,
        ImageFormat::TIFF,
        ImageFormat::TGA,
        ImageFormat::WEBP,
        ImageFormat::JPEG_XL,
        ImageFormat::HEIC,
        ImageFormat::JPEG_2000,
        ImageFormat::BMP,
        ImageFormat::PPM,
        ImageFormat::PSD,
        ImageFormat::QOI,
        ImageFormat::Farbfeld,
        ImageFormat::HDR,
    ] {
        let id = input::format_name(format);
        let entry = js_sys::Object::new();
        let flag = |value: bool| {
            let o = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&o, &"buffer".into(), &value.into());
            o
        };
        let _ = js_sys::Reflect::set(&entry, &"id".into(), &id.into());
        let _ = js_sys::Reflect::set(&entry, &"input".into(), &flag(format.has_decoder()));
        let _ = js_sys::Reflect::set(&entry, &"output".into(), &flag(format.has_encoder()));
        let _ = js_sys::Reflect::set(&object, &id.into(), &entry);
    }
    object.into()
}

/// Versions
#[wasm_bindgen(unchecked_return_type = "{ zune: string }")]
pub fn versions() -> JsValue {
    let object = js_sys::Object::new();
    let _ = js_sys::Reflect::set(&object, &"zune".into(), &env!("CARGO_PKG_VERSION").into());
    object.into()
}
