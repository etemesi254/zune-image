//! Decode arbitrary data, in lenient and strict mode, frame by frame.
#![no_main]

use libfuzzer_sys::fuzz_target;
use zune_core::bytestream::ZCursor;
use zune_core::options::DecoderOptions;
use zune_gif::GifDecoder;

fuzz_target!(|data: &[u8]| {
    for strict in [false, true] {
        let options = DecoderOptions::default()
            .set_strict_mode(strict)
            .set_max_width(4096)
            .set_max_height(4096);
        let mut decoder = GifDecoder::new_with_options(ZCursor::new(data), options);
        if decoder.decode_headers().is_err() {
            continue;
        }
        let mut canvas = vec![0; decoder.output_buffer_size().unwrap()];
        // a frame count from the header scan, bounded so the fuzzer stays fast
        let mut frames = 0;
        while decoder.more_frames() && frames < 64 {
            if decoder.decode_into(&mut canvas).is_err() {
                break;
            }
            frames += 1;
        }
    }
});
