#![no_main]

use libfuzzer_sys::fuzz_target;
use zune_tga::zune_core::bytestream::ZCursor;
use zune_tga::zune_core::options::DecoderOptions;

fuzz_target!(|data: &[u8]| {
    // TGA dimensions go up to 65535, keep allocations small
    let options = DecoderOptions::default()
        .set_max_width(4096)
        .set_max_height(4096);
    let mut decoder = zune_tga::TgaDecoder::new_with_options(ZCursor::new(data), options);
    let _ = decoder.decode();
});
