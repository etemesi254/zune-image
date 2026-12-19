//! Decode arbitrary data in every way, in lenient and strict mode.
#![no_main]

use libfuzzer_sys::fuzz_target;
use zune_core::bytestream::ZCursor;
use zune_core::options::DecoderOptions;
use zune_tiff::{Region, TiffDecoder};

/// Samples in an image, more would only make the fuzzer slow
const MAX_SAMPLES: usize = 1 << 22;

fuzz_target!(|data: &[u8]| {
    for strict in [false, true] {
        let options = DecoderOptions::default()
            .set_strict_mode(strict)
            .set_num_threads(1)
            .set_max_width(2048)
            .set_max_height(2048);
        let mut decoder = TiffDecoder::new_with_options(ZCursor::new(data), options);
        let _ = decoder.decode_headers();

        for page in 0..decoder.num_pages().min(4) {
            let selected = decoder.select_page(page).is_ok();
            let tags: Vec<u16> = decoder.tag_numbers().take(64).collect();
            for tag in tags {
                let _ = decoder.tag(tag);
            }
            if !selected {
                continue;
            }
            let info = decoder.info().unwrap();
            let (width, height) = (info.width, info.height);
            if width * height * info.samples_per_pixel > MAX_SAMPLES {
                continue;
            }
            let decoded = decoder.decode().is_ok();
            if decoded {
                let mut out = vec![0; decoder.output_buffer_size().unwrap()];
                decoder.decode_into(&mut out).unwrap();
                let components = decoder.colorspace().unwrap().num_components();
                let size = out.len() / components;
                let mut planes: Vec<&mut [u8]> = out.chunks_exact_mut(size).collect();
                let _ = decoder.decode_planes_into(&mut planes);
            }
            let _ = decoder.decode_samples();
            let region = Region {
                x: width / 3,
                y: height / 3,
                width: width / 2 + 1,
                height: height / 2 + 1,
            };
            let _ = decoder.decode_region(region);
            let _ = decoder.read_raw_chunk(0);
        }
    }
});
