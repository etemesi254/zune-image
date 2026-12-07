/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use std::path::{Path, PathBuf};

/// Get the parent directory from which this
/// crate is compiled from
pub fn sample_path() -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"));
    // get parent path
    path.parent().unwrap().to_owned()
}

/// stb_image's GIF decoder (v2.34, vendored in `c/`), the C baseline for the
/// GIF benchmarks
pub mod stb_gif {
    use std::ffi::c_int;

    extern "C" {
        fn zune_bench_stb_gif_all_frames(
            data: *const u8, len: c_int, width: *mut c_int, height: *mut c_int,
        ) -> c_int;
        fn zune_bench_stb_gif_frame_loop(data: *const u8, len: c_int) -> c_int;
    }

    /// Decode every frame with `stbi_load_gif_from_memory`, which returns
    /// them all composited in one buffer; returns the number of frames
    pub fn decode_all_frames(data: &[u8]) -> usize {
        let (mut w, mut h) = (0, 0);
        let len = c_int::try_from(data.len()).unwrap();
        // SAFETY: the pointer and length describe `data`, which outlives the call
        let frames = unsafe { zune_bench_stb_gif_all_frames(data.as_ptr(), len, &mut w, &mut h) };
        frames as usize
    }

    /// Decode every frame one at a time onto stb's canvas, without collecting
    /// them; returns the number of frames
    pub fn decode_frame_loop(data: &[u8]) -> usize {
        let len = c_int::try_from(data.len()).unwrap();
        // SAFETY: the pointer and length describe `data`, which outlives the call
        unsafe { zune_bench_stb_gif_frame_loop(data.as_ptr(), len) as usize }
    }
}
