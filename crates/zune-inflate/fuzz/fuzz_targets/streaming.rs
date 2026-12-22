//! The streaming decoder gives the same bytes as the one-shot decoder, however
//! the input is split into chunks, the output grows and the window slides.
#![no_main]

use libfuzzer_sys::fuzz_target;
use zune_inflate::{DecodeStatus, DeflateDecoder, DeflateOptions, StreamingDecoder};

/// The most bytes a stream may decode to, larger ones are skipped
const LIMIT: usize = 1 << 22;
/// The longest distance a match copies from
const WINDOW: usize = 32768;

/// A small generator, so that the sizes come from the input
struct Sizes(u32);

impl Sizes {
    fn next(&mut self, max: usize) -> usize {
        self.0 = self.0.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        1 + (self.0 >> 8) as usize % max
    }
}

/// Decode `stream` in chunks, returns all bytes and whether it finished
fn stream_decode(stream: &[u8], mut sizes: Sizes, slide: bool) -> (Vec<u8>, bool) {
    let mut decoder = StreamingDecoder::new();
    decoder.set_limit(LIMIT);
    let mut done = Vec::new();
    let mut out = vec![0; sizes.next(64)];
    let size = sizes.next(256).min(stream.len());
    let (mut chunk, mut rest) = stream.split_at(size);
    loop {
        let last = rest.is_empty();
        match decoder.decode_chunk(chunk, last, &mut out) {
            DecodeStatus::NeedsMoreInput => {
                assert!(!last, "the final chunk asked for more input");
                let size = sizes.next(256).min(rest.len());
                (chunk, rest) = rest.split_at(size);
            }
            // the same chunk is passed again
            DecodeStatus::NeedsMoreOutput { at_least } => {
                let offset = decoder.current_dest_offset();
                if slide && offset > 2 * WINDOW {
                    // keep the last window, as matches copy from it
                    let amount = offset - WINDOW;
                    done.extend_from_slice(&out[..amount]);
                    out.copy_within(amount..offset, 0);
                    decoder.slide_window(amount);
                }
                let grow = at_least.max(sizes.next(4096));
                out.resize(out.len() + grow, 0);
            }
            DecodeStatus::Finished => {
                done.extend_from_slice(&out[..decoder.current_dest_offset()]);
                return (done, true);
            }
            DecodeStatus::Error(_) | DecodeStatus::InputBackReferenceTooSmall { .. } => {
                return (done, false);
            }
        }
    }
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 5 {
        return;
    }
    let seed = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    let level = data[4];
    let input = &data[5..];

    // a valid stream of the input, which must decode exactly
    let compressed = miniz_oxide::deflate::compress_to_vec(input, level % 11);
    for slide in [false, true] {
        let (decoded, finished) = stream_decode(&compressed, Sizes(seed), slide);
        assert!(finished, "a valid stream did not finish");
        assert!(decoded == input, "the streaming decoder changed the data");
    }

    // the input as a stream, which must decode like the one-shot decoder
    let options = DeflateOptions::default().set_limit(LIMIT);
    let Ok(expected) = DeflateDecoder::new_with_options(input, options).decode_deflate() else {
        return;
    };
    let (decoded, finished) = stream_decode(input, Sizes(seed), true);
    if finished {
        assert!(decoded == expected, "streaming and one-shot decoding differ");
    }
});
