use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use zune_core::bytestream::ZCursor;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

struct PeakAlloc;

static ALLOCATED: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn record_growth(size: usize) {
    let now = ALLOCATED.fetch_add(size, Ordering::SeqCst) + size;
    PEAK.fetch_max(now, Ordering::SeqCst);
}

unsafe impl GlobalAlloc for PeakAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() {
            record_growth(layout.size());
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc_zeroed(layout);
        if !ptr.is_null() {
            record_growth(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
        ALLOCATED.fetch_sub(layout.size(), Ordering::SeqCst);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = System.realloc(ptr, layout, new_size);
        if !new_ptr.is_null() {
            if new_size >= layout.size() {
                record_growth(new_size - layout.size());
            } else {
                ALLOCATED.fetch_sub(layout.size() - new_size, Ordering::SeqCst);
            }
        }
        new_ptr
    }
}

// The counters are global, so this file holds one test. A second test would run beside it.
#[global_allocator]
static GLOBAL: PeakAlloc = PeakAlloc;

#[test]
fn metadata_past_the_limits_is_not_kept() {
    let base = include_bytes!("../../../test-images/jpeg/2029.jpg");
    let small_limit = DecoderOptions::default().jpeg_set_max_metadata_size(64 << 10);
    let (expected, base_peak) = decode_with_peak(base, DecoderOptions::default());

    let icc_chunk = segment(0xE2, &[b"ICC_PROFILE\0".as_slice(), &[1, 1, 0]].concat());
    let empty_xmp = extended_xmp_segment(1, &[]);
    let large_xmp = extended_xmp_segment(60_001, &[0; 60_000]);
    let cases = [
        (
            behind_the_scan(base, &icc_chunk, 100_000),
            DecoderOptions::default()
        ),
        (behind_the_scan(base, &empty_xmp, 100_000), small_limit),
        (behind_the_scan(base, &large_xmp, 40), small_limit)
    ];
    for (case, (data, options)) in cases.iter().enumerate() {
        let (pixels, peak) = decode_with_peak(data, *options);
        assert_eq!(pixels, expected, "case {case}");
        assert!(
            peak < base_peak + (1 << 20),
            "case {case}: decode allocated {peak} bytes at its peak, {base_peak} without metadata"
        );
    }
}

fn decode_with_peak(data: &[u8], options: DecoderOptions) -> (Vec<u8>, usize) {
    let before = ALLOCATED.load(Ordering::SeqCst);
    PEAK.store(before, Ordering::SeqCst);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(data), options);
    let pixels = decoder.decode().unwrap();
    let peak = PEAK.load(Ordering::SeqCst) - before;
    assert_eq!(decoder.icc_profile(), None);
    assert_eq!(decoder.info().unwrap().extended_xmp, None);
    (pixels, peak)
}

fn behind_the_scan(base: &[u8], segment: &[u8], count: usize) -> Vec<u8> {
    let eoi = base
        .windows(2)
        .rposition(|marker| marker == [0xFF, 0xD9])
        .unwrap();
    let mut data = base[..eoi].to_vec();
    for _ in 0..count {
        data.extend_from_slice(segment);
    }
    data.extend_from_slice(&base[eoi..]);
    data
}

fn extended_xmp_segment(total_size: u32, data: &[u8]) -> Vec<u8> {
    let mut body = b"http://ns.adobe.com/xmp/extension/\0".to_vec();
    body.extend_from_slice(b"0123456789abcdef0123456789abcdef");
    body.extend_from_slice(&total_size.to_be_bytes());
    body.extend_from_slice(&0_u32.to_be_bytes());
    body.extend_from_slice(data);
    segment(0xE1, &body)
}

fn segment(marker: u8, body: &[u8]) -> Vec<u8> {
    let mut segment = vec![0xFF, marker];
    segment.extend_from_slice(&(body.len() as u16 + 2).to_be_bytes());
    segment.extend_from_slice(body);
    segment
}
