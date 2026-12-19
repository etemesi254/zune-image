## zune-tga

A Truevision TGA (Targa) decoder and encoder.

This is part of the `zune-image` family of crates.

### Decoding
- Colour-mapped, true-colour and grayscale images (types 1, 2 and 3), raw or
  run-length encoded (types 9, 10 and 11)
- 8 and 16 bit grayscale, 15, 16, 24 and 32 bit colour, 8 and 16 bit colour map indices
- Every origin: bottom-up or top-down, left-to-right or right-to-left
- Output is 8 bit `Luma`, `LumaA`, `RGB` or `RGBA`

### Encoding
Uncompressed 8 bit `Luma`, `LumaA`, `RGB` and `RGBA`, top-down, with a TGA 2.0 footer.

### Usage
```rust
use zune_core::bytestream::ZCursor;
use zune_tga::TgaDecoder;

let file = std::fs::read("image.tga").unwrap();
let mut decoder = TgaDecoder::new(ZCursor::new(&file));
let pixels = decoder.decode().unwrap();
```

### Features
- `std`: `std::error::Error` for the error types. Disable it for `no_std` with `alloc`.
- `log`: log decoding details through `log`.

### License
This project is triple-licensed under MIT, Zlib and Apache 2.0.
