//! What the encoder writes decodes back to the input, with its own decoder and
//! with miniz_oxide's, at every level and with both match finders.
#![no_main]

use libfuzzer_sys::fuzz_target;
use zune_inflate::{DeflateDecoder, DeflateEncoder, DeflateEncodingOptions, MatchFinder};

fuzz_target!(|data: &[u8]| {
    let Some((&settings, data)) = data.split_first() else {
        return;
    };
    let match_finder = if settings & 0x10 == 0 { MatchFinder::Fast } else { MatchFinder::HashChain };
    let options = DeflateEncodingOptions::default()
        .set_level(settings & 0x0f)
        .set_match_finder(match_finder);

    let deflate = DeflateEncoder::new_with_options(data, options).encode_deflate();
    let other = miniz_oxide::inflate::decompress_to_vec(&deflate)
        .expect("miniz_oxide must decode the encoder's deflate output");
    assert!(other == data, "miniz_oxide decoded other data");
    let own = DeflateDecoder::new(&deflate)
        .decode_deflate()
        .expect("the encoder's deflate output must decode");
    assert!(own == data, "deflate round trip changed the data");

    let zlib = DeflateEncoder::new_with_options(data, options).encode_zlib();
    let other = miniz_oxide::inflate::decompress_to_vec_zlib(&zlib)
        .expect("miniz_oxide must decode the encoder's zlib output");
    assert!(other == data, "miniz_oxide decoded other zlib data");

    let gzip = DeflateEncoder::new_with_options(data, options).encode_gzip();
    let own = DeflateDecoder::new(&gzip)
        .decode_gzip()
        .expect("the encoder's gzip output must decode");
    assert!(own == data, "gzip round trip changed the data");
});
