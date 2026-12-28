## zune-png

A fast, safe PNG and APNG decoder and encoder.

## Features

- Decodes every standard PNG color type and bit depth, interlaced images and
  animated PNGs (APNG), with frame disposal and alpha blending
- Fast inflate decoder, and SIMD accelerated filters
- 8 bit and 16 bit output; images with fewer bits per sample are expanded to 8 bits
- Few allocations, and decoding into a buffer you provide
- Metadata: gamma, chromaticities, CICP, EXIF, ICC profiles, text chunks, physical
  size, modification time and HDR light levels
- An encoder for 8 and 16 bit images, palettes, transparency, EXIF, ICC
  profiles and text chunks, with five compression levels and animated PNG output
- `no_std` support (disable default features)

## Usage

```toml
[dependencies]
zune-png = "0.5"
```

### Decoding

```rust
use zune_core::bytestream::ZCursor;
use zune_core::result::DecodingResult;
use zune_png::PngDecoder;

fn main() {
    let data = std::fs::read("image.png").unwrap();
    let mut decoder = PngDecoder::new(ZCursor::new(&data));

    match decoder.decode().unwrap() {
        DecodingResult::U8(pixels) => { /* 8 bit, interleaved RGBRGB... */ }
        DecodingResult::U16(pixels) => { /* 16 bit */ }
        _ => unreachable!(),
    }
    let (width, height) = decoder.dimensions().unwrap();
    let colorspace = decoder.colorspace().unwrap();
}
```

Decoder options change the output, for example to always get 8 bit RGBA:

```rust
use zune_core::bytestream::ZCursor;
use zune_core::options::DecoderOptions;
use zune_png::PngDecoder;

fn main() {
    let data = std::fs::read("image.png").unwrap();
    let options = DecoderOptions::default()
        .png_set_strip_to_8bit(true)
        .png_set_add_alpha_channel(true);
    let mut decoder = PngDecoder::new_with_options(ZCursor::new(&data), options);
    let rgba: Vec<u8> = decoder.decode_raw().unwrap();
}
```

### Animated PNG

`decode` returns each frame's own pixels. A frame can cover only part of the
image, blend with what is below it, and be cleared or reverted after it is shown;
`ApngContext` keeps track of that and turns the frames into complete images:

```rust
use zune_core::bytestream::ZCursor;
use zune_core::result::DecodingResult;
use zune_png::{ApngContext, PngDecoder};

fn main() {
    let data = std::fs::read("animated.png").unwrap();
    let mut decoder = PngDecoder::new(ZCursor::new(&data));
    decoder.decode_headers().unwrap();

    let info = decoder.info().unwrap().clone();
    let colorspace = decoder.colorspace().unwrap();

    // one context and one canvas for the whole animation
    // (16 bit images use ApngContext::<u16> and a u16 canvas)
    let mut context = ApngContext::<u8>::new(&info, colorspace);
    let mut canvas = vec![0_u8; info.width * info.height * colorspace.num_components()];

    while decoder.more_frames() {
        decoder.decode_headers().unwrap();
        // read the frame information before decoding the frame
        let frame = decoder.frame_info().unwrap();
        if let DecodingResult::U8(pixels) = decoder.decode().unwrap() {
            context.process_frame(&frame, &pixels, &mut canvas).unwrap();
            // `canvas` is now the complete image for this frame
        }
    }
}
```

### Migrating from `post_process_image`

zune-png 0.5.2 and earlier composited APNG frames with the free function
`post_process_image`. It cannot follow the APNG specification without state kept
between frames, so it renders many animations incorrectly. It still works, but is
deprecated and will be removed in 0.6. Create an `ApngContext` before the frame
loop instead:

```rust
// before
let mut background: Option<Vec<u8>> = None;
while decoder.more_frames() {
    decoder.decode_headers()?;
    let frame = decoder.frame_info().unwrap();
    let pixels = decoder.decode_raw()?;
    post_process_image(&info, colorspace, &frame, &pixels,
                       background.as_deref(), &mut output, None)?;
    background = Some(output.clone());
}

// after
let mut context = ApngContext::<u8>::new(&info, colorspace);
while decoder.more_frames() {
    decoder.decode_headers()?;
    let frame = decoder.frame_info().unwrap();
    let pixels = decoder.decode_raw()?;
    context.process_frame(&frame, &pixels, &mut output)?;
}
```

The context keeps the previous frame and the backup canvas itself, and reads the
gamma from `info`.

### Encoding

```rust
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_core::options::{EncoderOptions, PngCompression};
use zune_png::PngEncoder;

fn main() {
    let pixels = vec![128_u8; 64 * 48 * 4];
    let options = EncoderOptions::new(64, 48, ColorSpace::RGBA, BitDepth::Eight)
        .set_png_compression_level(PngCompression::High);
    let mut png = Vec::new();
    PngEncoder::new(&pixels, options).encode(&mut png).unwrap();
}
```

- Colorspaces: `Luma`, `LumaA`, `RGB` and `RGBA`, at 8 or 16 bits. 16 bit samples
  are passed as bytes in big endian order.
- Palette images: `set_palette` and `set_trns`, with one 8 bit index per pixel.
- Metadata: `add_icc_profile`, `add_exif_segment`, `set_physical_size` and
  `add_text`.

| `PngCompression`     | Deflate level | 7680×4320 photo |
|----------------------|---------------|-----------------|
| `NoCompression`      | 0             | 99.7 MB         |
| `Fastest`            | 1             | 10.3 MB         |
| `Fast`               | 3             | 9.3 MB          |
| `Balanced` (default) | 6             | 7.1 MB          |
| `High`               | 9             | 6.4 MB          |

### Animated PNG

The image given to `PngEncoder::new` is the first frame; `add_frame` adds the
rest. A frame can cover part of the image, and has its own delay, disposal and
blending.

```rust
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;
use zune_png::{BlendOp, FrameInfo, PngEncoder};

fn main() {
    let (width, height) = (32, 32);
    let options = EncoderOptions::new(width, height, ColorSpace::RGBA, BitDepth::Eight);
    let background = [255_u8, 255, 255, 255].repeat(width * height);
    let dot = [255_u8, 0, 0, 255].repeat(4 * 4);

    let mut encoder = PngEncoder::new(&background, options);
    // loop forever; the first frame is shown for 100 ms
    encoder.set_animation(0, FrameInfo::new(width, height, 1, 10));
    // a red 4x4 dot moving right, 50 ms per step
    for step in 0..7 {
        let mut frame = FrameInfo::new(4, 4, 1, 20);
        frame.x_offset = step * 4;
        frame.y_offset = 14;
        frame.blend_op = BlendOp::Over;
        encoder.add_frame(&dot, frame);
    }
    let mut apng = Vec::new();
    encoder.encode(&mut apng).unwrap();
}
```

See the [documentation](https://docs.rs/zune-png) for more.

## Debug vs release

The decoder relies on platform specific intrinsics (SSE on x86, NEON on aarch64)
for speed, but they [perform poorly](https://godbolt.org/z/vPq57z13b)
in debug builds. To get reasonable performance even when compiling your program in
debug mode, add this to your `Cargo.toml`:

```toml
# `zune-png` package will be always built with optimizations
[profile.dev.package.zune-png]
opt-level = 3
```
