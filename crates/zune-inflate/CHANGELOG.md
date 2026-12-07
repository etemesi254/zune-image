## Version 0.2.55

- Compression: `DeflateEncoder` now compresses, at levels 0 (store) to 9 (default
  6), to raw deflate (`encode_deflate`, which now returns the bytes), zlib
  (`encode_zlib`) or gzip (`encode_gzip`, new). Levels 1 to 3 use a zstd-style
  fast match finder, 4 to 9 libdeflate's hash chains with greedy and lazy
  parsing. `DeflateEncodingOptions` (now public) sets the level, and
  `MatchFinder` lets either match finder be used at any level
- Add `StreamingDecoder`, a deflate decoder that takes its input in chunks of any
  size and writes to a buffer you own (`decode_chunk`, `slide_window`, `set_limit`)
- A truncated stream is now an error once the final chunk is passed, instead of
  asking for more input or decoding the zero padding after it as data
- Document the crate, `StreamingDecoder` and `DeflateEncoder`, with tested examples
- `#![forbid(unsafe_code)]`

## Version 0.2.54

- Add simple encoder
- Fix no_std compilation

## Version 0.2.52

- Add small fix for refilling where the decoder lacked bits

## Version 0.2.51

- Correctly check for limits in the inner loop

## Version 0.2.0

- Initial release

## Version 0.2.1

- Fix bug where raw deflate outputs would cause errors.

## Version 0.2.2

- Fix bug in which some paths would cause the stream not to refill

## Version 0.2.3

- Small performance improvements, especially on files with a lot of RLE redundant data

## Version 0.2.4

- Fix bug with some gzip that would cause errors during decoding
- Small performance improvement

## Version 0.2.41

- Improve documentation of exposed values

## Version 0.2.42

- Remove broken links in README.

## Version 0.2.50

- Mark library as `#[no_std]`
- Impl `std::error::Error` for library