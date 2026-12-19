#![no_main]

use libfuzzer_sys::fuzz_target;
use zune_c64::zune_core::bytestream::ZCursor;

fuzz_target!(|data: &[u8]| {
    let mut decoder = zune_c64::C64Decoder::new(ZCursor::new(data));
    let _ = decoder.decode();
});
