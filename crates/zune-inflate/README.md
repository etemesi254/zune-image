# zune-inflate

A fast deflate, zlib and gzip compressor and decompressor in safe Rust.

Both are based on Eric Biggers' [libdeflate] and have similar speed and
compression.

- Raw deflate, zlib and gzip decoding
- Whole buffer decoding with `DeflateDecoder`
- Streaming decoding with `StreamingDecoder`, for data that arrives in pieces
- Compression to raw deflate, zlib or gzip at levels 0 to 9, with a fast
  zstd-style match finder for levels 1 to 3 and libdeflate's hash chains for 4 to 9
- No `unsafe` code
- `no_std` support (needs `alloc`)

## Usage

```toml
[dependencies]
zune-inflate = "0.2"
```

### Decoding a whole buffer

Use the method for your format: `decode_deflate`, `decode_zlib` or `decode_gzip`.

```rust
use zune_inflate::DeflateDecoder;

fn main() {
    let compressed = std::fs::read("data.zlib").unwrap();
    let mut decoder = DeflateDecoder::new(&compressed);
    let decompressed = decoder.decode_zlib().unwrap();
}
```

`DeflateOptions` change how the decoder works, for example to limit the output
size of untrusted input:

```rust
use zune_inflate::{DeflateDecoder, DeflateOptions};

fn main() {
    let compressed = std::fs::read("data.gz").unwrap();
    let options = DeflateOptions::default()
        // fail instead of producing more than 10 MiB
        .set_limit(10 << 20);
    let mut decoder = DeflateDecoder::new_with_options(&compressed, options);
    let decompressed = decoder.decode_gzip().unwrap();
}
```

### Decoding a stream

`StreamingDecoder` takes raw deflate data one chunk at a time. Chunks can have any
size. When the output buffer is full it returns `NeedsMoreOutput`; grow the buffer
and pass the same chunk again.

```rust
use zune_inflate::{DecodeStatus, StreamingDecoder};

fn main() {
    let compressed = std::fs::read("data.deflate").unwrap();
    let mut decoder = StreamingDecoder::new();
    let mut output = vec![0_u8; 4096];
    let mut chunks = compressed.chunks(1000).peekable();

    'stream: while let Some(chunk) = chunks.next() {
        let is_final = chunks.peek().is_none();
        loop {
            match decoder.decode_chunk(chunk, is_final, &mut output) {
                // this chunk is used up, go to the next one
                DecodeStatus::NeedsMoreInput => break,
                // the output is full: grow it and pass the same chunk again
                DecodeStatus::NeedsMoreOutput { at_least } => {
                    output.resize(output.len() + at_least.max(4096), 0)
                }
                DecodeStatus::Finished => break 'stream,
                status => panic!("{status:?}"),
            }
        }
    }
    output.truncate(decoder.current_dest_offset());
}
```

To keep memory bounded, move the output you have used out of the buffer and call
`slide_window`, keeping at least the last 32 KiB.

### Encoding

```rust
use zune_inflate::{DeflateEncoder, DeflateEncodingOptions};

fn main() {
    let data = std::fs::read("data.bin").unwrap();
    // level 6 by default
    let zlib = DeflateEncoder::new(&data).encode_zlib();

    // or pick a level from 0 (store) to 9 (smallest)
    let options = DeflateEncodingOptions::default().set_level(9);
    let gzip = DeflateEncoder::new_with_options(&data, options).encode_gzip();
}
```

| Level | Match finder                    | Parsing |
|-------|---------------------------------|---------|
| 0     | none, data is stored            | -       |
| 1-3   | fast: one hash lookup per byte  | greedy  |
| 4     | hash chains                     | greedy  |
| 5-7   | hash chains, deeper each level  | lazy    |
| 8-9   | hash chains, deepest            | lazy2   |

The match finder can be chosen separately with `set_match_finder`. Levels 4 to 9
compress like the same libdeflate levels.

## Features

| Feature | Default | What it does                                     |
|---------|---------|--------------------------------------------------|
| `zlib`  | yes     | zlib decoding and encoding (Adler-32 checksums)  |
| `gzip`  | yes     | gzip decoding                                    |
| `std`   | yes     | use the standard library; without it, `no_std`   |

To use only zlib:

```toml
[dependencies]
zune-inflate = { version = "0.2", default-features = false, features = ["zlib"] }
```

## Compared to flate2

| Feature                      | `zune-inflate` | `flate2` |
|------------------------------|----------------|----------|
| deflate, zlib, gzip decoding | yes            | yes      |
| streaming decoding           | yes            | yes      |
| `Read`/`Write` adapters      | no             | yes      |
| compression levels           | 0-9            | 0-9      |

## Fuzzing

The decoders are fuzzed with data compressed by `miniz_oxide` and zlib-ng, with
corrupt and truncated input, and with the streaming decoder fed in random chunk
sizes. The encoder is fuzzed at every level and match finder, with its output
checked by both this crate and `miniz_oxide`. See the `fuzz` directory.

[libdeflate]: https://github.com/ebiggers/libdeflate
