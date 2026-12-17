## Zune-GIF

A fast GIF decoder and encoder, with animation support.

Part of the [zune-image](https://github.com/etemesi254/zune-image) family, and the GIF backend of
`zune-image`.

### Features

- Decodes GIF87a and GIF89a, still and animated, interlaced, with local and global palettes,
  transparency and every disposal method.
- Each frame decodes to the complete image (the canvas), one frame at a time onto a buffer you
  own: memory does not grow with the number of frames.
- Damaged files decode as far as their data goes, like browsers; strict mode reports them
  instead.
- Encodes Luma, LumaA, RGB and RGBA images and animations. Frames with 256 colors or fewer are
  stored exactly; others are reduced to a palette chosen per frame (median cut refined with
  k-means), optionally dithered. After the first frame only the changed rectangle is stored.
- `no_std` with `alloc`, no unsafe code.

### Decoding

```rust
use zune_core::bytestream::ZCursor;
use zune_gif::GifDecoder;

let data = std::fs::read("animation.gif").unwrap();
let mut decoder = GifDecoder::new(ZCursor::new(&data));
decoder.decode_headers().unwrap();

let mut canvas = vec![0; decoder.output_buffer_size().unwrap()];
while decoder.more_frames() {
    decoder.decode_headers().unwrap();
    let info = decoder.frame_info().unwrap();
    decoder.decode_into(&mut canvas).unwrap();
    // `canvas` is the whole image for this frame, in decoder.colorspace(),
    // shown for info.delay hundredths of a second
}
```

The canvas is RGB, or RGBA when any pixel can be transparent.

### Encoding

```rust
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;
use zune_gif::GifEncoder;

let (width, height) = (32, 16);
let frames: Vec<Vec<u8>> = (0..4_u8).map(|i| vec![i * 60; width * height * 4]).collect();
let options = EncoderOptions::new(width, height, ColorSpace::RGBA, BitDepth::Eight);

let mut encoder = GifEncoder::new(&frames[0], options);
encoder.set_animation(0, 10); // loop forever, 100 ms for the first frame
for frame in &frames[1..] {
    encoder.add_frame(frame, 10);
}
let mut gif = Vec::new();
encoder.encode(&mut gif).unwrap();
```

### Through zune-image

With the `gif` feature (on by default), `Image::open("a.gif")` reads every frame and
`image.save("a.gif")` writes an animated GIF.