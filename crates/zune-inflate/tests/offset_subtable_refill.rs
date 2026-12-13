//! Regression test: a literal, a length that needs a subtable and an offset that
//! needs a subtable can together consume more bits than the fast loop had buffered.
//! The stream below is valid (zlib, miniz_oxide and libdeflate decode it); it used
//! to underflow `bits_left` and panic with "range start index out of range".

use zune_inflate::DeflateDecoder;

/// Dynamic block: literal 'a' has an 11-bit code, length symbol 284 a 15-bit code
/// and distance symbol 29 a 15-bit code (+13 extra bits). After 32 KiB of history
/// it repeats `'a', match(len 257, dist 32768)`.
const STREAM_HEX: &[&str] = &[
    "edfd01902449922449228b9a47d6de030000000000000000000000000000000000000000000000000000000000000000",
    "000000000000000000400300000000000000000000000000000000000000000000000000000000000000000000000000",
    "00000000000000000000000000000000000000000000000000000000000000000000000000000000000c000000000000",
    "000000000000003c21b1a87964f5ec3d000000000000c04b922449922449922449922449922449922449922449922449",
    "9224499224499224499224499224499224499224499224fffbfffbffffffffdfffdffffffffffffefffefffffffff7ff",
    "f7ffffffff7f",
];

fn stream() -> Vec<u8> {
    let hex: String = STREAM_HEX.concat();
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn offset_subtable_after_length_subtable_does_not_underflow() {
    let data = stream();
    let expected = miniz_oxide::inflate::decompress_to_vec(&data).unwrap();
    assert_eq!(expected.len(), 33799);

    let out = DeflateDecoder::new(&data).decode_deflate().unwrap();
    assert!(out == expected, "output differs from miniz_oxide");
}

#[test]
fn streaming_offset_after_literals_and_length_does_not_underflow() {
    use zune_inflate::{DecodeStatus, StreamingDecoder};

    let data = stream();
    let expected = miniz_oxide::inflate::decompress_to_vec(&data).unwrap();

    let mut decoder = StreamingDecoder::new();
    let mut out = vec![0; expected.len()];
    match decoder.decode_chunk(&data, true, &mut out) {
        DecodeStatus::Finished => {}
        status => panic!("unexpected status {status:?}"),
    }
    assert!(
        out[..decoder.current_dest_offset()] == expected[..],
        "output differs from miniz_oxide"
    );
}
