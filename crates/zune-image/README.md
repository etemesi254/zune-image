# zune-image

An image library that ties the `zune-` family of decoders, encoders and image
operations together behind one `Image` type.

- **One type for every image.** Grayscale or RGB, 8 bit, 16 bit or `f32`, still or
  animated: all are an [`Image`], so code does not have to be generic over pixel
  types.
- **Fast.** The decoders are among the fastest available in Rust, and many
  operations use SIMD and multiple threads.
- **Safe.** The decoders are fuzz tested, and the only `unsafe` code is SIMD
  intrinsics.
- **Pick what you need.** Every format is a Cargo feature.

Image processing operations (resize, blur, crop, color adjustments, ...) live in
the companion crate [zune-imageprocs], which works on the same `Image` type. The
command line tool built on both is [zune-bin](https://github.com/etemesi254/zune-image/tree/dev/crates/zune-bin).

```toml
[dependencies]
zune-image = "0.5"
zune-imageprocs = "0.5" # optional, for image processing operations
```

## Contents

- [Quick start](#quick-start)
- [Formats](#formats)
- [The `Image` type](#the-image-type)
- [Pixels](#pixels)
- [Reading and writing](#reading-and-writing)
- [Metadata](#metadata)
- [Channel masks](#channel-masks)
- [Operations and pipelines](#operations-and-pipelines)
- [Custom decoders](#custom-decoders)
- [Cargo features](#cargo-features)
- [Without the standard library](#without-the-standard-library)

## Quick start

```rust
use zune_core::colorspace::ColorSpace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;

fn main() -> Result<(), ImageErrors> {
    // the format is detected from the file contents
    let mut image = Image::open("photo.jpg")?;
    println!("{:?} {:?} {:?}", image.dimensions(), image.colorspace(), image.depth());

    // convert to grayscale, then save; the extension picks the format
    image.convert_color(ColorSpace::Luma)?;
    image.save("gray.png")?;
    Ok(())
}
```

With [zune-imageprocs], operations become methods on the image through its
`FilterExt` trait:

```rust
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_imageprocs::resize::{ResizeDimensions, ResizeMethod};
use zune_imageprocs::FilterExt;

fn main() -> Result<(), ImageErrors> {
    Image::open("photo.jpg")?
        .resize(ResizeDimensions::FitWithin(800, 600), ResizeMethod::Lanczos3)?
        .gaussian_blur(1.5)?
        .save("small.jpg")?;
    Ok(())
}
```

## Formats

| Format                  | Decoder          | Encoder                      | Feature     |
|-------------------------|------------------|------------------------------|-------------|
| JPEG                    | [zune-jpeg]      | [jpeg-encoder]               | `jpeg`      |
| PNG, APNG               | [zune-png]       | [zune-png]                   | `png`       |
| GIF, animated GIF       | [zune-gif]       | [zune-gif]                   | `gif`       |
| TIFF, BigTIFF           | [zune-tiff]      | [zune-tiff]                  | `tiff`      |
| C64 Koala Painter, Advanced Art Studio, Art Studio, Doodle | [zune-c64] | - | `c64` |
| WebP                    | [image-webp]     | [image-webp], lossless only  | `webp`      |
| JPEG XL                 | [jxl-oxide]      | [zune-jpegxl], lossless only | `jpeg-xl`   |
| QOI                     | [zune-qoi]       | [zune-qoi]                   | `qoi`       |
| PPM, PGM, PBM, PAM, PFM | [zune-ppm]       | [zune-ppm]                   | `ppm`       |
| Farbfeld                | [zune-farbfeld]  | [zune-farbfeld]              | `farbfeld`  |
| Radiance HDR            | [zune-hdr]       | [zune-hdr]                   | `hdr`       |
| BMP                     | [zune-bmp]       | -                            | `bmp`       |
| PSD                     | [zune-psd]       | -                            | `psd`       |
| HEIC                    | [zune-heic]      | -                            | `heic`      |
| JPEG 2000               | [hayro-jpeg2000] | -                            | `jpeg_2000` |

Animated PNGs and GIFs decode to one frame per animation frame and are written
back as animations, with each frame's delay and the loop count
([`ImageMetadata::loop_count`](https://docs.rs/zune-image/latest/zune_image/metadata/struct.ImageMetadata.html#method.loop_count)).
So an animated GIF saves as an APNG and an APNG as a GIF; frames with more than
256 colors or partial transparency are reduced to fit GIF, others convert
exactly.

All of them are enabled by default. Formats are detected from the data, not the
file name ([`ImageFormat::guess_format`]), and you can check at runtime what is
compiled in with [`ImageFormat::has_decoder`] and [`ImageFormat::has_encoder`].

JPEG compressed TIFFs need both the `tiff` and the `jpeg` feature.

C64 pictures have no signature: `Image::open` recognises them by their extension
(`koa`, `kla`, `gig`, `ocp`, `mpi`, `mpic`, `aas`, `art`, `hpi`, `dd`, `ddp`), and
`Image::read` does not recognise them at all.

Your own decoders can be plugged in with [`register_decoder`], for new formats
or in place of a built-in one; see [Custom decoders](#custom-decoders).

## The `Image` type

An [`Image`] has

- a **colorspace** (`RGB`, `RGBA`, `Luma`, `CMYK`, `YCbCr`, `HSL`, ...) that says
  how many channels it has and what they mean,
- a **bit depth**: `u8`, `u16` or `f32` samples,
- one or more **frames**; images with more than one are animated, and
  operations apply to every frame,
- **metadata**: EXIF, an ICC profile, the transfer characteristics, and the
  alpha state.

Pixels are stored **planar**: every channel is its own buffer, so an RGB image
holds a red, a green and a blue plane rather than interleaved `RGBRGB...`
triplets. Most image operations are simpler and faster on planes, and
interleaved data is converted when an image is created or encoded.

Colorspace and depth conversions are built in:

```rust
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_image::image::Image;

let mut image = Image::fill(128_u8, ColorSpace::RGB, 64, 48);

image.convert_color(ColorSpace::RGBA).unwrap(); // adds an opaque alpha channel
image.convert_depth(BitDepth::Sixteen).unwrap(); // 0..=255 becomes 0..=65535

assert_eq!(image.colorspace(), ColorSpace::RGBA);
assert_eq!(image.depth(), BitDepth::Sixteen);
```

## Pixels

Create an image from interleaved pixels, a function, or a constant:

```rust
use zune_core::colorspace::ColorSpace;
use zune_image::image::Image;

// interleaved data, e.g. from another library: RGBRGB...
let pixels = vec![0_u8; 32 * 16 * 3];
let from_pixels = Image::from_u8(&pixels, 32, 16, ColorSpace::RGB);

// a gradient; the closure gets the row (y), the column (x) and the pixel
let gradient = Image::from_fn::<u8, _>(256, 64, ColorSpace::RGB, |_y, x, px| {
    px[0] = x as u8; // red increases to the right
    px[1] = 0;
    px[2] = 255 - x as u8;
});

let white = Image::fill(1.0_f32, ColorSpace::Luma, 8, 8);
```

Read pixels one at a time with [`Image::pixels`], or work on whole channels,
which is much faster:

```rust
use zune_core::colorspace::ColorSpace;
use zune_image::image::Image;

let mut image = Image::fill(100_u8, ColorSpace::RGB, 4, 4);

// pixel by pixel
for (y, x, pixel) in image.pixels::<u8>().unwrap() {
    assert_eq!(&pixel[..3], &[100, 100, 100], "at {x},{y}");
}

// channel by channel: brighten every color channel (`true` leaves alpha alone)
for channel in image.channels_mut(true) {
    for sample in channel.reinterpret_as_mut::<u8>().unwrap() {
        *sample = sample.saturating_add(50);
    }
}

// or get interleaved data back out
assert!(image.flatten_to_u8()[0].iter().all(|&s| s == 150));
```

For heavier per-pixel work, [`Image::par_process_regions`] splits the image into
horizontal strips and processes them on multiple threads.

## Reading and writing

### Reading

The format is always detected from the data, so the same calls read every
format. Anything that is `BufRead + Seek` can be read from:

```rust
use std::fs::File;
use std::io::BufReader;

use zune_core::bytestream::ZCursor;
use zune_core::options::DecoderOptions;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;

fn main() -> Result<(), ImageErrors> {
    // a file path
    let from_path = Image::open("photo.jpg")?;

    // bytes in memory: a Vec<u8>, a &[u8] (e.g. from include_bytes!), a download, ...
    let bytes: Vec<u8> = std::fs::read("photo.png")?;
    let from_bytes = Image::read(ZCursor::new(&bytes), DecoderOptions::default())?;
    let slice: &[u8] = &bytes;
    let from_slice = Image::read(ZCursor::new(slice), DecoderOptions::default())?;

    // an open file, or any other reader that can seek
    let file = BufReader::new(File::open("photo.webp")?);
    let from_reader = Image::read(file, DecoderOptions::default())?;
    let cursor = std::io::Cursor::new(bytes);
    let from_cursor = Image::read(cursor, DecoderOptions::default())?;

    // standard input cannot seek, so read it into memory first
    let mut stdin = Vec::new();
    std::io::Read::read_to_end(&mut std::io::stdin(), &mut stdin)?;
    let from_stdin = Image::read(ZCursor::new(&stdin), DecoderOptions::default())?;
    Ok(())
}
```

- **Untrusted input:** decoder options set limits, and the `*_with_options`
  variants take them:
  `Image::open_with_options(path, DecoderOptions::default().set_max_width(10_000).set_max_height(10_000))`.
- **Only the dimensions and format:** [`decode_info`] reads the headers without
  decoding the pixels.
- **A URL:** with the `web` feature, [`Image::open_web`] downloads and decodes an
  image.

### Writing

| Method                                                                  | Writes to                                      | Format                                                |
|-------------------------------------------------------------------------|------------------------------------------------|-------------------------------------------------------|
| `save(path)` / `save_with_options(path, options)`                       | a file                                         | from the extension (any case)                         |
| `save_to(path, format)` / `save_to_with_options(path, format, options)` | a file                                         | given                                                 |
| `write_to_vec(format)` / `write_to_vec_with_options(format, options)`   | a new `Vec<u8>`                                | given                                                 |
| `encode(format, sink)` / `encode_with_options(format, options, sink)`   | any writer: a file, a `Vec<u8>`, a socket, ... | given                                                 |
| `write_with_encoder(encoder, sink)`                                     | any writer                                     | the encoder's, configured however that encoder allows |

The `*_with_options` variants take [`EncoderOptions`]: the quality, the effort,
progressive JPEG, whether to strip metadata, and the number of threads.

```rust
use zune_core::options::EncoderOptions;
use zune_image::codecs::ImageFormat;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;

fn main() -> Result<(), ImageErrors> {
    let image = Image::open("photo.png")?;

    // to a file: the extension picks the format, or name it
    image.save("copy.jpg")?;
    image.save_to("copy.data", ImageFormat::QOI)?;

    // with options
    let options = EncoderOptions::default()
        .set_quality(85)
        .set_jpeg_encode_progressive(true)
        .set_strip_metadata(true);
    image.save_with_options("web.jpg", options)?;

    // to memory
    let png: Vec<u8> = image.write_to_vec(ImageFormat::PNG)?;
    let jpeg = image.write_to_vec_with_options(ImageFormat::JPEG, options)?;

    // to anything that can be written to
    let mut out = std::io::BufWriter::new(std::fs::File::create("copy.webp")?);
    image.encode(ImageFormat::WEBP, &mut out)?;
    Ok(())
}
```

When a format cannot store the image's depth or colorspace (16 bit to JPEG,
say), the encoder converts a copy; the image itself is not changed. Saving to a
format without an encoder fails before the file is created or truncated.

## Metadata

```rust
use zune_image::image::Image;

let mut image = Image::open("photo.jpg").unwrap();
let metadata = image.metadata();

// EXIF fields, parsed by kamadak-exif (`metadata` feature)
if let Some(fields) = metadata.exif() {
    for field in fields {
        println!("{}: {}", field.tag, field.display_value());
    }
}

// the ICC profile, as raw bytes
if let Some(icc) = metadata.icc_chunk() {
    println!("ICC profile of {} bytes", icc.len());
}

// metadata is written back when encoding; remove what you don't want to keep
image.metadata_mut().remove_icc_chunk();
```

## Channel masks

A channel mask limits operations to some channels, like ImageMagick's
`-channel`. Operations that change the image's shape (resize, crop, rotate, ...)
still apply to every channel.

```rust
use zune_core::colorspace::ColorSpace;
use zune_image::channel_mask::ChannelMask;
use zune_image::image::Image;

let mut image = Image::fill(10_u8, ColorSpace::RGB, 4, 4);

// only the green channel
image.set_channel_mask(ChannelMask::parse("G").unwrap());
image.apply_with_channel_mask(|image| {
    // stand-in for an operation that changes every channel
    for channel in image.channels_mut(false) {
        channel.reinterpret_as_mut::<u8>().unwrap().fill(200);
    }
    Ok::<(), ()>(())
}).unwrap();

let pixel = image.pixels::<u8>().unwrap().next().unwrap().2;
assert_eq!(&pixel[..3], &[10, 200, 10]);
```

Operations from zune-imageprocs honour the mask on their own. `ChannelMask::parse`
accepts letters (`"RGB"`, `"CMYK"`, `"A"`), names (`"red"`, `"alpha"`, `"all"`)
and channel numbers (`"0,2"`). Alpha is only changed by filters that normally
skip it (like invert) when the mask names it explicitly.

## Operations and pipelines

Three traits connect everything:

- [`DecoderTrait`] turns encoded data into an `Image`,
- [`OperationsTrait`] changes an `Image`; every operation in zune-imageprocs
  implements it, and so can your own,
- [`EncoderTrait`] turns an `Image` into encoded data.

An operation is run with `execute`, which returns an error if the operation does
not support the image's colorspace or depth, and otherwise runs it, honouring the
channel mask. A [`Pipeline`] queues images (or decoders) and operations, and runs
every operation on every image:

```rust
use zune_core::colorspace::ColorSpace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::pipelines::Pipeline;
use zune_image::traits::OperationsTrait;
use zune_imageprocs::blur::Blur;
use zune_imageprocs::invert::Invert;

fn main() -> Result<(), ImageErrors> {
    // one operation on one image
    let mut image = Image::fill(40_u8, ColorSpace::RGB, 64, 64);
    Blur::new(2.0).execute(&mut image)?;

    // several operations on several images
    let mut pipeline = Pipeline::new();
    pipeline.chain_image(image);
    pipeline.chain_image(Image::fill(200_u8, ColorSpace::Luma, 32, 32));
    pipeline.chain_operations(Box::new(Invert::new()));
    pipeline.chain_operations(Box::new(Blur::new(1.0)));
    pipeline.advance_to_end()?;

    for image in pipeline.images() {
        println!("{:?}", image.dimensions());
    }
    Ok(())
}
```

Images of the same size, depth and colorspace can also be added and subtracted
with `+` and `-`.

## Custom decoders

Register a decoder with [`register_decoder`], giving it an `ImageFormat` and a
function that creates the decoder (a type implementing [`DecoderTrait`]). For an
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

## Cargo features

All features are enabled by default (`all`). To keep only what you use:

```toml
zune-image = { version = "0.5", default-features = false, features = ["jpeg", "png", "threads", "simd"] }
```

| Feature                                                                                              | What it adds                                                                            |
|------------------------------------------------------------------------------------------------------|-----------------------------------------------------------------------------------------|
| `std`                                                                                                | The standard library: opening and saving files, `std::io` readers, runtime SIMD detection; see [Without the standard library](#without-the-standard-library) |
| `jpeg`, `png`, `gif`, `webp`, `jpeg-xl`, `qoi`, `ppm`, `farbfeld`, `hdr`, `bmp`, `psd`, `heic`, `jpeg_2000`, `tiff`, `c64` | The format (see [Formats](#formats))                                             |
| `common_formats`                                                                                     | `jpeg`, `png`, `gif`, `webp` and `bmp`                                                  |
| `extra_formats`                                                                                      | All the other formats                                                                   |
| `image_formats`                                                                                      | All formats                                                                             |
| `no_std_formats`                                                                                     | The formats that work without `std`: all but `webp`, `jpeg-xl` and `jpeg_2000`          |
| `threads`                                                                                            | Multi-threaded image operations (strips processed in parallel with [rayon]), JPEG XL decoding and encoding, and copies of large images |
| `simd`                                                                                               | Explicit SIMD code paths (AVX2 and SSE4.1 on x86, chosen at runtime)                    |
| `metadata`                                                                                           | EXIF parsing and writing, via [kamadak-exif]                                            |
| `uhdr`                                                                                               | Ultra HDR JPEGs (with a gain map) are decoded with the gain map applied, as 8 bit RGB   |
| `serde-support`                                                                                      | `serde` serialization of image metadata                                                 |
| `log`                                                                                                | Diagnostics via the [log] crate                                                         |
| `web`                                                                                                | [`Image::open_web`], via [ureq]                                                         |
| `all`                                                                                                | Everything above except `web` and `no_std_formats` (the default)                        |

`webp`, `jpeg-xl`, `jpeg_2000`, `threads`, `metadata`, `uhdr`, `serde-support` and
`web` need the standard library, so they turn on `std`.

## Without the standard library

With `default-features = false` and without `std`, zune-image is `no_std` and needs
only `core` and `alloc`:

```toml
zune-image = { version = "0.5", default-features = false, features = ["no_std_formats"] }
```

Decoding, encoding, colorspace and depth conversions, and custom decoders all work
on data in memory: read with `Image::read` and a [`ZCursor`], write with
`write_to_vec` or `encode`. What changes:

- `Image::open`, `save` and the other file functions need `std`.
- SIMD code paths are chosen from the target features the crate is compiled with
  (e.g. `-C target-feature=+avx2`), as there is no runtime detection.
- Operations run on one thread.
- Float functions come from [libm] through `num-traits`, and the decoder registry is
  guarded by a spin lock.

## License

Licensed under any of MIT, Apache 2.0 or Zlib, at your option.

[`Image`]: https://docs.rs/zune-image/latest/zune_image/image/struct.Image.html
[`Image::pixels`]: https://docs.rs/zune-image/latest/zune_image/image/struct.Image.html#method.pixels
[`Image::par_process_regions`]: https://docs.rs/zune-image/latest/zune_image/image/struct.Image.html#method.par_process_regions
[`Image::open_web`]: https://docs.rs/zune-image/latest/zune_image/image/struct.Image.html#method.open_web
[`decode_info`]: https://docs.rs/zune-image/latest/zune_image/utils/fn.decode_info.html
[`EncoderOptions`]: https://docs.rs/zune-core/latest/zune_core/options/struct.EncoderOptions.html
[`ImageFormat::guess_format`]: https://docs.rs/zune-image/latest/zune_image/codecs/enum.ImageFormat.html#method.guess_format
[`ImageFormat::has_decoder`]: https://docs.rs/zune-image/latest/zune_image/codecs/enum.ImageFormat.html#method.has_decoder
[`ImageFormat::has_encoder`]: https://docs.rs/zune-image/latest/zune_image/codecs/enum.ImageFormat.html#method.has_encoder
[`register_decoder`]: https://docs.rs/zune-image/latest/zune_image/codecs/fn.register_decoder.html
[`DecoderTrait`]: https://docs.rs/zune-image/latest/zune_image/traits/trait.DecoderTrait.html
[`OperationsTrait`]: https://docs.rs/zune-image/latest/zune_image/traits/trait.OperationsTrait.html
[`EncoderTrait`]: https://docs.rs/zune-image/latest/zune_image/traits/trait.EncoderTrait.html
[`Pipeline`]: https://docs.rs/zune-image/latest/zune_image/pipelines/struct.Pipeline.html
[zune-imageprocs]: https://crates.io/crates/zune-imageprocs
[zune-jpeg]: https://crates.io/crates/zune-jpeg
[zune-png]: https://crates.io/crates/zune-png
[zune-gif]: https://crates.io/crates/zune-gif
[zune-tiff]: https://crates.io/crates/zune-tiff
[zune-c64]: https://crates.io/crates/zune-c64
[zune-qoi]: https://crates.io/crates/zune-qoi
[zune-ppm]: https://crates.io/crates/zune-ppm
[zune-farbfeld]: https://crates.io/crates/zune-farbfeld
[zune-hdr]: https://crates.io/crates/zune-hdr
[zune-bmp]: https://crates.io/crates/zune-bmp
[zune-psd]: https://crates.io/crates/zune-psd
[zune-heic]: https://crates.io/crates/zune-heic
[zune-jpegxl]: https://crates.io/crates/zune-jpegxl
[jpeg-encoder]: https://crates.io/crates/jpeg-encoder
[jxl-oxide]: https://crates.io/crates/jxl-oxide
[image-webp]: https://crates.io/crates/image-webp
[hayro-jpeg2000]: https://crates.io/crates/hayro-jpeg2000
[kamadak-exif]: https://crates.io/crates/kamadak-exif
[log]: https://crates.io/crates/log
[libm]: https://crates.io/crates/libm
[rayon]: https://crates.io/crates/rayon
[`ZCursor`]: https://docs.rs/zune-core/latest/zune_core/bytestream/struct.ZCursor.html
[ureq]: https://crates.io/crates/ureq
