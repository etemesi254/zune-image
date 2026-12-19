//! Whatever decodes re-encodes, and decodes back to the same samples.
#![no_main]

use libfuzzer_sys::fuzz_target;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_tiff::{Compression, TiffDecoder, TiffEncoder};

fuzz_target!(|data: &[u8]| {
    let options = DecoderOptions::default()
        .set_num_threads(1)
        .set_max_width(512)
        .set_max_height(512);
    let mut decoder = TiffDecoder::new_with_options(ZCursor::new(data), options);
    if decoder.decode_headers().is_err() {
        return;
    }
    let info = decoder.info().unwrap().clone();
    if info.samples_per_pixel > 16 {
        return;
    }
    let Ok(samples) = decoder.decode_samples() else {
        return;
    };
    let colorspace = match info.samples_per_pixel {
        1 => ColorSpace::Luma,
        n => ColorSpace::MultiBand((n as u32).try_into().unwrap()),
    };
    for compression in [
        Compression::None,
        Compression::PackBits,
        Compression::Lzw,
        Compression::Deflate,
    ] {
        let mut encoder =
            TiffEncoder::new_with_samples(&samples, info.width, info.height, colorspace);
        encoder.set_compression(compression);
        let mut out = Vec::new();
        encoder.encode(&mut out).unwrap();
        let again = TiffDecoder::new(ZCursor::new(&out))
            .decode_samples()
            .expect("encoder output must decode");
        // as bytes, NaN is not equal to itself
        assert!(again.as_bytes() == samples.as_bytes());
    }
});
