//! Whatever decodes re-encodes, and decodes back to the same frames.
#![no_main]

use libfuzzer_sys::fuzz_target;
use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::ZCursor;
use zune_core::options::{DecoderOptions, EncoderOptions};
use zune_gif::{GifDecoder, GifEncoder};

fn decode(data: &[u8]) -> Option<(usize, usize, zune_core::colorspace::ColorSpace, Vec<(Vec<u8>, u16)>)> {
    let options = DecoderOptions::default().set_max_width(512).set_max_height(512);
    let mut decoder = GifDecoder::new_with_options(ZCursor::new(data), options);
    decoder.decode_headers().ok()?;
    let (w, h) = decoder.dimensions()?;
    let mut canvas = vec![0; decoder.output_buffer_size()?];
    let mut frames = Vec::new();
    while decoder.more_frames() && frames.len() < 16 {
        decoder.decode_headers().ok()?;
        let Some(info) = decoder.frame_info() else { break };
        decoder.decode_into(&mut canvas).ok()?;
        frames.push((canvas.clone(), info.delay));
    }
    (!frames.is_empty()).then_some((w, h, decoder.colorspace(), frames))
}

fuzz_target!(|data: &[u8]| {
    let Some((w, h, colorspace, frames)) = decode(data) else { return };
    let options = EncoderOptions::new(w, h, colorspace, BitDepth::Eight);
    let mut encoder = GifEncoder::new(&frames[0].0, options);
    if frames.len() > 1 {
        encoder.set_animation(0, frames[0].1);
        for (f, d) in &frames[1..] {
            encoder.add_frame(f, *d);
        }
    }
    let mut out = Vec::new();
    encoder.encode(&mut out).unwrap();
    let (w2, h2, colorspace2, again) = decode(&out).expect("encoder output must decode");
    assert_eq!((w, h, frames.len()), (w2, h2, again.len()));
    let rgba = |p: &[u8], c: zune_core::colorspace::ColorSpace| -> Vec<u8> {
        if c.num_components() == 4 {
            p.to_vec()
        } else {
            p.chunks_exact(3).flat_map(|x| [x[0], x[1], x[2], 255]).collect()
        }
    };
    // frames with at most 255 opaque colors are stored exactly
    let fits = frames.iter().all(|(f, _)| {
        let mut colors = std::collections::HashSet::new();
        for p in rgba(f, colorspace).chunks_exact(4) {
            if p[3] == 255 {
                colors.insert([p[0], p[1], p[2]]);
            }
        }
        colors.len() <= 255
    });
    for ((a, da), (b, db)) in frames.iter().zip(&again) {
        // a still image has no delay to keep
        if frames.len() > 1 {
            assert_eq!(da, db);
        }
        let (ra, rb) = (rgba(a, colorspace), rgba(b, colorspace2));
        assert_eq!(ra.len(), rb.len());
        if fits {
            assert!(ra == rb, "frame changed in the round trip");
        }
    }
});
