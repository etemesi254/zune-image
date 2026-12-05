use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use zune_core::bytestream::ZCursor;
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
fn a_dqt_segment_keeps_only_the_last_table_of_each_slot() {
    let base = include_bytes!("../../../test-images/jpeg/2029.jpg");
    let dqt = base
        .windows(2)
        .position(|marker| marker == [0xFF, 0xDB])
        .unwrap();
    let length = u16::from_be_bytes([base[dqt + 2], base[dqt + 3]]);
    // A decoy table in the slot of the first real table, which replaces it.
    let decoy = constant_qt_table(base[dqt + 4] & 0x0F, 255);
    let unused_slot = constant_qt_table(3, 1);
    let tables = 1008;

    let mut data = base[..2].to_vec();
    data.extend_from_slice(&[0xFF, 0xDB]);
    data.extend_from_slice(&((tables * unused_slot.len() + 2) as u16).to_be_bytes());
    for _ in 0..tables {
        data.extend_from_slice(&unused_slot);
    }
    data.extend_from_slice(&base[2..dqt + 2]);
    data.extend_from_slice(&(length + decoy.len() as u16).to_be_bytes());
    data.extend_from_slice(&decoy);
    data.extend_from_slice(&base[dqt + 4..]);

    let before = ALLOCATED.load(Ordering::SeqCst);
    PEAK.store(before, Ordering::SeqCst);
    let mut decoder = JpegDecoder::new(ZCursor::new(&data));
    decoder.decode_headers().unwrap();
    let peak = PEAK.load(Ordering::SeqCst) - before;
    assert!(
        peak < 256 << 10,
        "decode_headers allocated {peak} bytes at its peak"
    );

    let pixels = decoder.decode().unwrap();
    assert_eq!(
        pixels,
        JpegDecoder::new(ZCursor::new(base)).decode().unwrap()
    );
}

fn constant_qt_table(slot: u8, value: u8) -> [u8; 65] {
    let mut table = [value; 65];
    table[0] = slot;
    table
}
