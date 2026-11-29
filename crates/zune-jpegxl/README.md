## zune-jpegxl

A simple, fast and fully safe JPEG XL encoder.

This is a lossless modular JPEG XL encoder, based on libjxl's fast-lossless
encoder, with the following features:

- Lossless encoding
- 8-bit and 16-bit samples
- Grayscale, grayscale + alpha, RGB and RGBA images
- Color metadata: the transfer function and primaries/white point written to the image header
- Multithreaded encoding (via the `threads` feature)
- `no_std` support (with `alloc`)
- No `unsafe` code (`#![forbid(unsafe_code)]`)

## Usage

Add the latest version to your `Cargo.toml`

With `cargo add`

```shell
cargo add zune-jpegxl zune-core
```

Or directly in your `Cargo.toml`

```toml
zune-jpegxl = "0.5"
zune-core = "0.5"
```

Then use `JxlSimpleEncoder` to encode an image. The input is raw interleaved
pixels whose length must be exactly `width * height * components * bytes_per_sample`.

```rust
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;
use zune_jpegxl::{JxlEncodeErrors, JxlSimpleEncoder};

fn main() -> Result<(), JxlEncodeErrors> {
    let (width, height) = (16, 16);
    // 16x16 RGB, 8 bits per sample
    let pixels = vec![127_u8; width * height * 3];

    let options = EncoderOptions::new(width, height, ColorSpace::RGB, BitDepth::Eight);
    let encoder = JxlSimpleEncoder::new(&pixels, options);

    // anything implementing `ZByteWriterTrait` works as a sink:
    // `&mut Vec<u8>`, `&mut [u8]`, or any `std::io::Write` (e.g. a `File`)
    let mut output = vec![];
    let bytes_written = encoder.encode(&mut output)?;
    assert_eq!(bytes_written, output.len());
    Ok(())
}
```

### 16-bit images

16-bit samples are passed as bytes, each sample being two `u8`s in **native endian**.

```rust
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;
use zune_jpegxl::{JxlEncodeErrors, JxlSimpleEncoder};

fn main() -> Result<(), JxlEncodeErrors> {
    let samples: Vec<u16> = (0..4 * 4).map(|x| x * 4096).collect();
    let bytes: Vec<u8> = samples.iter().flat_map(|x| x.to_ne_bytes()).collect();

    let options = EncoderOptions::new(4, 4, ColorSpace::Luma, BitDepth::Sixteen);
    let mut output = vec![];
    JxlSimpleEncoder::new(&bytes, options).encode(&mut output)?;
    Ok(())
}
```

### Color metadata

By default the image is tagged as sRGB (sRGB transfer function, sRGB primaries,
D65 white point). The samples are always written as given; these settings only
tell a decoder how to interpret them.

```rust
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::{ColorCharacteristics, ColorSpace};
use zune_core::options::EncoderOptions;
use zune_jpegxl::{JxlEncodeErrors, JxlSimpleEncoder};

fn main() -> Result<(), JxlEncodeErrors> {
    let pixels = vec![0_u8; 8 * 8 * 3];
    let options = EncoderOptions::new(8, 8, ColorSpace::RGB, BitDepth::Eight);

    let mut encoder = JxlSimpleEncoder::new(&pixels, options);
    // not every transfer function can be named in a JPEG XL header
    assert!(JxlSimpleEncoder::names_color_characteristics(ColorCharacteristics::Linear));
    encoder.set_color_characteristics(ColorCharacteristics::Linear);
    // custom primaries/white point (CIE xy) can be set with `set_color_primaries`

    let mut output = vec![];
    encoder.encode(&mut output)?;
    Ok(())
}
```

- `set_color_characteristics`: sRGB, Rec. 709, linear, PQ, HLG and SMPTE 428 are
  written by name, gamma 2.2 and 2.8 as a gamma value. Anything else makes
  `encode` fail; use `JxlSimpleEncoder::names_color_characteristics` to check first.
- `set_color_primaries`: takes a `zune_core::colorspace::ColorPrimaries` with
  CIE `x`/`y` for each primary and the white point (`z` is unused). Grayscale
  images only use the white point.

### Threads and effort

Threading and effort are configured through `EncoderOptions`:

```rust
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;

let options = EncoderOptions::new(1024, 1024, ColorSpace::RGBA, BitDepth::Eight)
    .set_num_threads(4) // 1 forces single-threaded encoding
    .set_effort(64);    // clamped to 0..=127, higher compresses better but is slower
```

## Limitations

- Width and height must each be at least 2
- Supported colorspaces: `Luma`, `LumaA`, `RGB`, `RGBA`
- Supported depths: `BitDepth::Eight`, `BitDepth::Sixteen`
- Lossless only; no palette or lossy (VarDCT) modes

## Features

- `std` (default): link against the standard library
- `threads` (default): use multiple threads for encoding; requires `std`, otherwise a no-op
- `log`: report encoder configuration via the `log` crate

## License

Licensed under any of MIT, Apache-2.0 or Zlib, at your option.
