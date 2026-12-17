//! Regression test: a stored block close to the end of the input, where the bit
//! buffer contains zero padding, used to rewind the input position too far, so the
//! next block header was read from the stored block's LEN/NLEN bytes.

use zune_inflate::DeflateDecoder;

#[test]
fn empty_fixed_block_after_stored_block_at_end_of_input() {
    // fixed (empty), stored (empty, non-final), fixed (empty, final)
    let data = [0x02, 0x00, 0x00, 0x00, 0xff, 0xff, 0x03, 0x00];
    let out = DeflateDecoder::new(&data).decode_deflate().unwrap();
    assert!(out.is_empty());
}

#[test]
fn zlib_sync_flush_then_finish_raw() {
    // zlib (raw, level 6): compress(b"a"), Z_SYNC_FLUSH, Z_FINISH
    let data = [0x4a, 0x04, 0x00, 0x00, 0x00, 0xff, 0xff, 0x03, 0x00];
    let out = DeflateDecoder::new(&data).decode_deflate().unwrap();
    assert_eq!(out, b"a");
}
