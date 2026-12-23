# zune-image

A family of fast, safe image codecs and image processing routines in Rust, with a
command line tool and bindings for Python, C and JavaScript (WebAssembly).

Guides, API references, benchmarks and a playground that runs in your browser are at
**[zune-image.com](https://zune-image.com)**.

The crates aim for the following, in order of priority:
- **Correctness:** same or similar output to already established decoders
- **Performance:** on par with or better than the reference libraries. For example,
  `zune-jpeg` should replace `libjpeg-turbo` without a noticeable loss of speed.
- **Safety:** minimal `unsafe` code; the main exception is SIMD intrinsics.
- **Robustness:** decoders are fuzz tested, and bugs found are fixed promptly.
- **Ease of use:** a consistent API across decoders, encoders and operations.
- **Fast compile times:** no dependencies on huge crates, and small, commented code.

```rust
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_imageprocs::resize::{ResizeDimensions, ResizeMethod};
use zune_imageprocs::FilterExt;

fn main() -> Result<(), ImageErrors> {
    // the format is detected from the file contents, the output format from the extension
    Image::open("photo.jpg")?
        .resize(ResizeDimensions::FitWithin(800, 600), ResizeMethod::Lanczos3)?
        .gaussian_blur(1.5)?
        .save("small.webp")?;
    Ok(())
}
```

## Contents

- [Features](#features)
- [Formats](#formats)
- [Custom decoders](#custom-decoders)
- [Crates](#crates)
- [Command line](#command-line)
- [Bindings](#bindings)
- [Safety](#safety)
- [Repository structure](#repository-structure)
- [Benchmarks](#benchmarks)
- [Fuzzing](#fuzzing)

## Features

- **One image type.** Grayscale or RGB, 8-bit, 16-bit or `f32`, still or animated:
  everything is an `Image`, so your code does not have to be generic over pixel types.
  Decoders keep the image's depth until you change it, so HDR stays HDR and a 16-bit
  PNG stays 16-bit.

- **Fast.**
    - The decoders and encoders are among the fastest available in Rust;
      see the [benchmark results](./benchmarks/benchmark-results.md).
    - Hand-written SIMD where it matters, for example the
      [IDCT](crates/zune-jpeg/src/idct/avx2.rs) in [zune-jpeg](crates/zune-jpeg),
      [PNG filters](crates/zune-png/src/filters/sse4.rs) in [zune-png](crates/zune-png)
      and [alpha premultiplication](crates/zune-imageprocs/src/premul_alpha/std_simd.rs)
      in [zune-imageprocs](crates/zune-imageprocs).
    - Compute-heavy operations use multiple threads.
    - Micro-benchmarks for filters and codecs catch regressions.

- **Extensive.**
    - `u8`, `u16` and `f32` images throughout, in decoders, encoders and filters, so
      HDR images can be processed without losing precision.
    - Multi-band images, with up to 4 billion bands.
    - Animated images: APNG and animated GIF decode to one frame per animation frame
      and are written back as animations, with each frame's delay and the loop count.
      An animated GIF can be saved as an APNG and an APNG as a GIF.
    - Operations work on every frame of an animation.
    - Colour conversions that preserve bit depth: going from CMYK to HSL is one
      `image.convert_color` call. ICC profiles are applied with `--color-transform`
      or the `ColorTransform` operation.
    - Many image operations (below), plus channel masks to apply an operation to some
      channels only, like ImageMagick's `-channel`.
    - Lossless decoders are tested to be bit-identical with other decoders; see
      [Adding a test](docs/AddingATest.md).

- **Image operations,** in [zune-imageprocs](crates/zune-imageprocs):
    - Geometry: resize (exact, fit, fill, percentage), crop, pad, trim, rotate, flip,
      mirror, transpose, auto-orient and affine transforms.
    - Filters: gaussian, box, median and bilateral blurs, sharpen, convolution,
      dilate and erode, and edge detection (sobel, scharr).
    - Tone and colour: exposure, gamma, brightness, contrast, contrast stretching,
      HSV adjustments, colour matrices, transfer curves, thresholding, invert,
      Hald CLUTs and `fx` expressions.
    - Combining images: composite with 25 modes, covering the Porter-Duff operators
      and the W3C blend modes (multiply, screen, overlay, soft light, difference and
      the rest), blend, append, smush, average and SSIM. Compositing works on
      animations frame by frame, and a still source is drawn on every frame.

- **Easy to use.**
    - Decoders implement `decode_headers` to read an image's information without
      decoding its pixels.
    - Decoders implement `new` with default options and `new_with_options` for
      custom ones, plus common methods such as `dimensions`, `colorspace` and `depth`.
    - Operations implement `OperationsTrait`, decoders `DecoderTrait` and encoders
      `EncoderTrait`. You can register your own decoders, for new formats or in
      place of a built-in one; see [Custom decoders](#custom-decoders).

## Formats

| Format                  | Decoder          | Encoder                       | Animation | `no_std` [^1] |
|-------------------------|------------------|-------------------------------|-----------|---------------|
| JPEG                    | zune-jpeg        | [jpeg-encoder]                | -         | Yes           |
| PNG, APNG               | zune-png         | zune-png                      | Yes       | Yes           |
| GIF                     | zune-gif         | zune-gif                      | Yes       | Yes           |
| TIFF, BigTIFF           | zune-tiff        | zune-tiff                     | -         | Yes           |
| TGA                     | zune-tga         | zune-tga                      | -         | Yes           |
| WebP                    | [image-webp]     | [image-webp] (lossless only)  | -         | -             |
| JPEG XL                 | [jxl-oxide]      | zune-jpegxl (lossless only)   | Yes       | Yes [^2]      |
| HEIC / HEIF             | zune-heic        | -                             | -         | Yes           |
| JPEG 2000               | [hayro-jpeg2000] | -                             | -         | -             |
| QOI                     | zune-qoi         | zune-qoi                      | -         | Yes           |
| PPM, PGM, PBM, PAM, PFM | zune-ppm         | zune-ppm                      | -         | Yes           |
| Farbfeld                | zune-farbfeld    | zune-farbfeld                 | -         | Yes           |
| Radiance HDR            | zune-hdr         | zune-hdr                      | -         | Yes           |
| BMP                     | zune-bmp         | -                             | -         | Yes           |
| PSD                     | zune-psd         | -                             | -         | Yes           |

Every format is a Cargo feature of `zune-image`, and all are enabled by default.
Formats are detected from the data, not the file name. JPEGs with Ultra HDR gain
maps are supported through the `uhdr` feature.

zune-image and zune-imageprocs work without the standard library too, with `core`
and `alloc`: turn off their default `std` feature. Images are then read from and
written to memory, and every format marked `Yes` above is available; see
[Without the standard library](crates/zune-image/README.md#without-the-standard-library).

[^1]: For the `zune-` crates in the row. Crates from other projects are marked `-`.
[^2]: The encoder loses its threading support.

## Custom decoders

Register a decoder with `register_decoder`, giving it an `ImageFormat` and a
function that creates the decoder (a type implementing `DecoderTrait`). For an
`ImageFormat::Custom` format, `Image::open` then decodes files whose extension is
the format's name. To recognise the format from its contents, wherever the data
comes from, also register its signature with `register_format_detection_hook`.

```rust
use zune_core::colorspace::ColorSpace;
use zune_image::codecs::{
    register_decoder, register_format_detection_hook, BoxableReader, ImageFormat,
};
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::DecoderTrait;

// A made-up format: "TINY", the width and height as one byte each, then RGB pixels
struct TinyDecoder<R> {
    reader: R,
}

impl<R: BoxableReader> DecoderTrait for TinyDecoder<R> {
    fn decode(&mut self) -> Result<Image, ImageErrors> {
        let mut data = Vec::new();
        self.reader.read_remaining(&mut data)?;

        let Some(&[width, height]) = data.get(4..6) else {
            return Err("truncated TINY image".into());
        };
        let (width, height) = (width as usize, height as usize);
        if data.len() != 6 + width * height * 3 {
            return Err("truncated TINY image".into());
        }
        Ok(Image::from_u8(&data[6..], width, height, ColorSpace::RGB))
    }
    fn dimensions(&self) -> Option<(usize, usize)> {
        None
    }
    fn out_colorspace(&self) -> ColorSpace {
        ColorSpace::RGB
    }
    fn name(&self) -> &'static str {
        "tiny"
    }
}

fn main() -> Result<(), ImageErrors> {
    const TINY: ImageFormat = ImageFormat::Custom("tiny");
    register_decoder(TINY, |reader, _options| Ok(Box::new(TinyDecoder { reader })));
    // recognise the format from its contents, not only from the extension
    register_format_detection_hook(TINY, b"TINY", None);

    Image::open("picture.tiny")?.save("picture.png")?;
    Ok(())
}
```

Signatures are checked before the built-in ones. A signature can have a mask to
ignore some of its bytes, and a format with several signatures registers each
one. Registering a built-in format such as `ImageFormat::PNG` replaces its decoder.

## Crates

| Crate                                    | What it is                                                                 |
|------------------------------------------|----------------------------------------------------------------------------|
| [zune-image](crates/zune-image)          | The `Image` type, tying the codecs and operations together                 |
| [zune-imageprocs](crates/zune-imageprocs) | Image processing operations                                                |
| [zune-core](crates/zune-core)            | Shared types: colorspaces, bit depths, options and byte streams            |
| [zune-jpeg](crates/zune-jpeg)            | JPEG decoder                                                               |
| [zune-png](crates/zune-png)              | PNG and APNG decoder and encoder                                           |
| [zune-gif](crates/zune-gif)              | GIF decoder and encoder, with animation                                    |
| [zune-tiff](crates/zune-tiff)            | TIFF and BigTIFF decoder and encoder                                       |
| [zune-tga](crates/zune-tga)              | TGA (Targa) decoder and encoder                                            |
| [zune-heic](crates/zune-heic)            | HEIC / HEIF decoder, with its own HEVC decoder                             |
| [zune-jpegxl](crates/zune-jpegxl)        | Lossless JPEG XL encoder                                                   |
| [zune-qoi](crates/zune-qoi)              | QOI decoder and encoder                                                    |
| [zune-ppm](crates/zune-ppm)              | PPM, PGM, PBM, PAM and PFM decoder and encoder                             |
| [zune-farbfeld](crates/zune-farbfeld)    | Farbfeld decoder and encoder                                               |
| [zune-hdr](crates/zune-hdr)              | Radiance HDR decoder and encoder                                           |
| [zune-bmp](crates/zune-bmp)              | BMP decoder                                                                |
| [zune-psd](crates/zune-psd)              | PSD decoder                                                                |
| [zune-inflate](crates/zune-inflate)      | Deflate, zlib and gzip decompressor and compressor                         |
| [zune-isobmff](crates/zune-isobmff)      | ISO base media file format box parsing, used by the HEIF decoder           |
| [zune-bin](crates/zune-bin)              | The `zune` command line tool                                               |
| [zune-python](crates/zune-python)        | Python bindings (`zil`)                                                    |
| [zune-capi](crates/zune-capi)            | C bindings                                                                 |
| [zune-wasm](crates/zune-wasm)            | WebAssembly bindings for JavaScript and TypeScript                         |

## Command line

[zune-bin](crates/zune-bin) builds the `zune` tool, which decodes, processes and
encodes images with the same codecs and operations as the library. It has two modes:

```shell
# pipeline mode: operations run in the order they are written
zune -i photo.jpg --auto-orient --resize 1200x1200 --quality 85 -o small.jpg

# ImageMagick mode: accepts ImageMagick 7 syntax, so existing scripts switch over with few changes
zune magick photo.jpg -auto-orient -resize 1200x1200 -quality 85 small.jpg
```

Prebuilt binaries for Linux, macOS and Windows are attached to
[releases](https://github.com/etemesi254/zune-image/releases); see the
[zune-bin README](crates/zune-bin/README.md) for installing and for every option,
and [Examples.md](Examples.md) for more uses.

## Bindings

- **Python:** [zune-python](crates/zune-python) provides the `zil` module, with
  `numpy` arrays in and out and type stubs for editors.
- **C:** [zune-capi](crates/zune-capi), with the header in `include/zil.h`.
- **JavaScript and TypeScript:** [zune-wasm](crates/zune-wasm), on npm as
  [`zune-image`](https://www.npmjs.com/package/zune-image), runs in browsers,
  Web Workers, Node, Deno and Bun, with no native dependencies. Its chainable API
  follows [sharp](https://sharp.pixelplumbing.com/), so sharp's documentation carries
  over, while the work is done by zune's own codecs and operations:

  ```js
  import init, { zune } from "zune-image";

  await init();
  const output = await zune(input).resize(320, 240).rotate(90).webp().toBuffer();
  ```

## Safety

`unsafe` is allowed for one purpose in the image crates: platform-specific
intrinsics (SIMD), and only where speed really matters. Most of it will go away once
[portable SIMD](https://github.com/rust-lang/portable-simd) is stable. Some crates
are `#![forbid(unsafe_code)]`.

The exceptions are foreign interfaces, which need `unsafe` by nature: the C bindings,
and zune-heic's opt-in Apple VideoToolbox hardware decoder.

Crashes are treated as serious bugs and fixed as quickly as possible, whichever
decoder or routine they are in.

## Repository structure

- `crates`: the library code, one crate per directory, each prefixed with `zune-`
  (see [Crates](#crates)).
- `tests`: image tests, mostly reading from `test-images`.
- `benchmarks`: benchmarks comparing the crates with other popular image libraries.
- `fuzz-corpus`: interesting image files used for fuzzing.
- `test-images`: images for testing various parts of the decoders.
- `docs`: [usage guides](docs/usage/README.md) for Rust, Python, C and JavaScript, and
  documentation on [adding a test](docs/AddingATest.md),
  [a decoder](docs/AddingNewDecoder.md) and [a colorspace](docs/AddingANewColorspace.md).

## Why yet another image library

Rust already has a good image library, [image-rs](https://github.com/image-rs/image).
Compare the overall speed of operations, decoding and applying operations like
blurring, and let the numbers speak for themselves.

## Benchmarks

Results are in [benchmark-results.md](./benchmarks/benchmark-results.md), and older
ones [online]. To reproduce them:

```shell
git clone https://github.com/etemesi254/zune-image
cd ./zune-image
cargo bench --workspace
```

Some benchmarks compare against libvips, so it must be installed; the
[benchmarks README](benchmarks/README.md) has the steps, and a script that turns
Criterion's output into tables. A single group runs with, for example,
`cargo bench --workspace "hdr"`.

## Fuzzing

Decoders are tested in CI so new changes do not introduce regressions, and
critical decoders are fuzz tested in CI every day to catch bugs.

## License

MIT, Apache-2.0 or Zlib, at your option.

[online]: https://etemesi254.github.io/posts/Zune-Benchmarks/

[jpeg-encoder]: https://github.com/vstroebel/jpeg-encoder

[jxl-oxide]: https://github.com/tirr-c/jxl-oxide

[image-webp]: https://github.com/image-rs/image-webp

[hayro-jpeg2000]: https://github.com/LaurenzV/hayro
