## zune-bmp

A lean, mean and green BMP decoder and encoder.

This crate contains a fast implemtnation of a BMP decoder
with battery included support for the esoteric parts of the spec

### Features
- RLE support
- 1-bit,4-bit,8-bit,16-bit,24-bit and 32-bit support
- Performant

### Usage
First add the project to your library/binary

```toml
zune-bmp = "0.4" # Or use cargo add zune-bmp
```

Then you can toy with the other configs


```rust
use zune_bmp::BmpDecoder;
use zune_bmp::BmpDecoderErrors;

fn main()->Result<(),BmpDecodeErrors>{
    let decoder:Vec<u8> = BmpDecoder::new(b"BMP").decode()?;

}

```

### Encoding

`BmpEncoder` takes 8 bit pixels, top row first. It writes uncompressed BMP
with a grey palette for Luma, 24 bit BGR for RGB, or 32 bit BGRA for RGBA.
RGBA uses an sRGB `BITMAPV5HEADER` with explicit channel masks and no embedded
color profile.

```rust
use zune_bmp::BmpEncoder;
use zune_bmp::zune_core::bit_depth::BitDepth;
use zune_bmp::zune_core::colorspace::ColorSpace;
use zune_bmp::zune_core::options::EncoderOptions;

let pixels = [255, 0, 0, 0, 255, 0];
let options = EncoderOptions::new(2, 1, ColorSpace::RGB, BitDepth::Eight);
let mut file = vec![];
BmpEncoder::new(&pixels, options).encode(&mut file).unwrap();
```

### Security
The decoder is continuously fuzz tested in CI to ensure it does not crash on malicious input in case a sample causes it to crash, an issue would be welcome.
