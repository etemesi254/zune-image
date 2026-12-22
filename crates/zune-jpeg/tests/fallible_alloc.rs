/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use zune_core::bytestream::ZCursor;
#[cfg(feature = "scaled")]
use zune_core::colorspace::ColorSpace;
#[cfg(feature = "scaled")]
use zune_core::options::DecoderOptions;
use zune_jpeg::errors::DecodeErrors;
use zune_jpeg::JpegDecoder;
#[cfg(feature = "scaled")]
use zune_jpeg::JpegScale;

struct CappingAllocator;

static MAX_SINGLE_ALLOC: AtomicUsize = AtomicUsize::new(usize::MAX);
static REJECTED_ALLOCS: AtomicUsize = AtomicUsize::new(0);

// The cap and counters are process-global, so this file holds a single #[test]
// function to avoid concurrent libtest threads allocating while the cap is active.
#[global_allocator]
static ALLOCATOR: CappingAllocator = CappingAllocator;

unsafe impl GlobalAlloc for CappingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if layout.size() > MAX_SINGLE_ALLOC.load(Ordering::Relaxed) {
            REJECTED_ALLOCS.fetch_add(1, Ordering::Relaxed);
            return core::ptr::null_mut();
        }
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        if layout.size() > MAX_SINGLE_ALLOC.load(Ordering::Relaxed) {
            REJECTED_ALLOCS.fetch_add(1, Ordering::Relaxed);
            return core::ptr::null_mut();
        }
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if new_size > MAX_SINGLE_ALLOC.load(Ordering::Relaxed) {
            REJECTED_ALLOCS.fetch_add(1, Ordering::Relaxed);
            return core::ptr::null_mut();
        }
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

struct AllocCapGuard;

impl AllocCapGuard {
    fn new(max_single_alloc: usize) -> Self {
        REJECTED_ALLOCS.store(0, Ordering::SeqCst);
        MAX_SINGLE_ALLOC.store(max_single_alloc, Ordering::SeqCst);
        Self
    }

    fn rejected(&self) -> usize {
        REJECTED_ALLOCS.load(Ordering::SeqCst)
    }
}

impl Drop for AllocCapGuard {
    fn drop(&mut self) {
        MAX_SINGLE_ALLOC.store(usize::MAX, Ordering::SeqCst);
    }
}

#[test]
fn fallible_allocations_return_errors_on_oom() {
    #[cfg(feature = "scaled")]
    decode_scaled_into_returns_error_on_oom();
    decode_returns_error_on_oom();
    decode_into_returns_error_on_oom();
    scanline_output_returns_error_on_oom();
    metadata_parsing_and_icc_profile_handle_oom();
}

#[cfg(feature = "scaled")]
fn decode_scaled_into_returns_error_on_oom() {
    let data = include_bytes!("../../../test-images/jpeg/2029.jpg").as_slice();
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::RGBA);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    decoder.decode_headers().unwrap();

    let output_size = decoder
        .scaled_output_buffer_size(JpegScale::Half)
        .unwrap();
    let mut output = vec![0u8; output_size];

    let (result, rejected) = {
        // Larger than small fixed-size state (e.g. Box<ScanDecodeState> with
        // arithmetic tables enabled), smaller than ScaledPlane::samples for
        // 2029.jpg at half scale.
        let guard = AllocCapGuard::new(16 * 1024);
        let result = decoder.decode_scaled_into(JpegScale::Half, &mut output);
        (result, guard.rejected())
    };

    assert!(
        matches!(result, Err(DecodeErrors::FormatStatic(_))),
        "expected FormatStatic OOM error, got {result:?}"
    );
    assert!(rejected > 0, "expected allocator cap to reject ScaledPlane allocation");
}

fn decode_returns_error_on_oom() {
    let data = include_bytes!("../../../test-images/jpeg/2029.jpg").as_slice();
    let mut decoder = JpegDecoder::new(ZCursor::new(data));
    decoder.decode_headers().unwrap();
    let output_size = decoder.output_buffer_size().unwrap();
    assert!(output_size > 16 * 1024);

    let (result, rejected) = {
        let guard = AllocCapGuard::new(output_size - 1);
        let result = decoder.decode();
        (result, guard.rejected())
    };

    assert!(
        matches!(result, Err(DecodeErrors::FormatStatic(_))),
        "expected FormatStatic OOM error, got {result:?}"
    );
    assert!(rejected > 0, "expected allocator cap to reject output buffer allocation");
}

fn decode_into_returns_error_on_oom() {
    let data = include_bytes!("../../../test-images/jpeg/medium_horiz_samp_2500x1786.jpg").as_slice();
    let mut decoder = JpegDecoder::new(ZCursor::new(data));
    decoder.decode_headers().unwrap();
    let output_size = decoder.output_buffer_size().unwrap();
    let mut output = vec![0u8; output_size];

    let (result, rejected) = {
        // Smaller than MCU row/upsampling buffers for a 2500px-wide image,
        // larger than fixed-size decoder state structs (including under arith).
        let guard = AllocCapGuard::new(16 * 1024);
        let result = decoder.decode_into(&mut output);
        (result, guard.rejected())
    };

    assert!(
        matches!(result, Err(DecodeErrors::FormatStatic(_))),
        "expected FormatStatic OOM error, got {result:?}"
    );
    assert!(rejected > 0, "expected allocator cap to reject MCU/upsampling buffer allocation");
}

fn scanline_output_returns_error_on_oom() {
    let data = include_bytes!("../../../test-images/jpeg/medium_horiz_samp_2500x1786.jpg").as_slice();
    let mut decoder = JpegDecoder::new(ZCursor::new(data));
    decoder.decode_headers().unwrap();
    let (width, _) = decoder.dimensions().unwrap();
    let row_bytes = width * decoder.output_colorspace().unwrap().num_components();
    let mut scanline_buf = vec![0u8; row_bytes];

    let (result, rejected) = {
        // Smaller than the scanline staging stripe buffer (2500 * 3 * 8+ bytes),
        // larger than fixed-size session structs.
        let guard = AllocCapGuard::new(16 * 1024);
        let mut session = decoder.scanline_output();
        let result = session.read_scanlines(&mut scanline_buf, row_bytes);
        (result, guard.rejected())
    };

    assert!(
        matches!(result, Err(DecodeErrors::FormatStatic(_))),
        "expected FormatStatic OOM error, got {result:?}"
    );
    assert!(rejected > 0, "expected allocator cap to reject scanline staging/row buffer allocation");
}

fn metadata_parsing_and_icc_profile_handle_oom() {
    // Build a minimal header stream containing an APP2 ICC_PROFILE segment of 20 KiB.
    let icc_payload = vec![0x42u8; 20 * 1024];
    let marker_len = (2 + b"ICC_PROFILE\0".len() + 2 + icc_payload.len()) as u16;
    let mut jpeg = Vec::new();
    jpeg.extend_from_slice(&[0xFF, 0xD8]); // SOI
    jpeg.extend_from_slice(&[0xFF, 0xE2]); // APP2
    jpeg.extend_from_slice(&marker_len.to_be_bytes());
    jpeg.extend_from_slice(b"ICC_PROFILE\0");
    jpeg.push(1); // seq_no
    jpeg.push(1); // num_markers
    jpeg.extend_from_slice(&icc_payload);
    // Append the rest of a valid JPEG after SOI.
    let base = include_bytes!("../../../test-images/jpeg/2029.jpg");
    jpeg.extend_from_slice(&base[2..]);

    // 1. OOM during APP2 marker body / chunk copy in decode_headers returns Err.
    let mut header_decoder = JpegDecoder::new(ZCursor::new(jpeg.as_slice()));
    let (header_result, header_rejected) = {
        let guard = AllocCapGuard::new(16 * 1024);
        let result = header_decoder.decode_headers();
        (result, guard.rejected())
    };
    assert!(
        matches!(header_result, Err(DecodeErrors::FormatStatic(_))),
        "expected FormatStatic OOM error during header parsing, got {header_result:?}"
    );
    assert!(header_rejected > 0, "expected allocator cap to reject APP2 metadata allocation");

    // 2. OOM during icc_profile() assembly returns None cleanly.
    let mut icc_decoder = JpegDecoder::new(ZCursor::new(jpeg.as_slice()));
    icc_decoder.decode_headers().unwrap();
    let (icc_result, icc_rejected) = {
        let guard = AllocCapGuard::new(16 * 1024);
        let result = icc_decoder.icc_profile();
        (result, guard.rejected())
    };
    assert!(icc_result.is_none(), "expected None on OOM in icc_profile()");
    assert!(icc_rejected > 0, "expected allocator cap to reject ICC assembly allocation");
}
