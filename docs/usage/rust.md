# Using zune-image from Rust

[Overview](README.md) · **Rust** · [Python](python.md) · [C](c.md) · [JavaScript](javascript.md)

- [Install](#install)
- [Quick start](#quick-start)
- [Open images](#open-images)
- [Save images](#save-images)
- [Work with pixels](#work-with-pixels)
- [Depth and colorspace](#depth-and-colorspace)
- [Resize, crop and rotate](#resize-crop-and-rotate)
- [Filters](#filters)
- [Tone and color](#tone-and-color)
- [Combine images](#combine-images)
- [Change only some channels](#change-only-some-channels)
- [Animations](#animations)
- [Metadata and color profiles](#metadata-and-color-profiles)
- [Handle errors](#handle-errors)
- [Only in Rust](#only-in-rust)

## Install

```toml
[dependencies]
zune-image = { git = "https://github.com/etemesi254/zune-image", branch = "dev" }
zune-imageprocs = { git = "https://github.com/etemesi254/zune-image", branch = "dev", features = ["exif"] }
zune-core = { git = "https://github.com/etemesi254/zune-image", branch = "dev" }
```

The 0.5 releases on crates.io work the same way, but are older: some formats and methods
in this guide are not in them.

| Crate             | What it has                                                          |
|-------------------|----------------------------------------------------------------------|
| `zune-image`      | `Image`, and opening and saving it. Each format is a Cargo feature, all are on by default |
| `zune-imageprocs` | Resizing, filters and other operations. The `exif` feature is for `auto_orient`, `draw`, `text` and `system-fonts` are for [drawing](#draw-shapes-and-text) |
| `zune-core`       | Types both use: `ColorSpace`, `BitDepth`, and the options             |

If you need one format only, use its crate directly, such as
[zune-jpeg](../../crates/zune-jpeg) or [zune-png](../../crates/zune-png).

## Quick start

```rust
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_imageprocs::resize::{ResizeDimensions, ResizeMethod};
use zune_imageprocs::FilterExt;

fn main() -> Result<(), ImageErrors> {
    Image::open("photo.jpg")?
        .auto_orient()?
        .resize(ResizeDimensions::ShrinkToFit(800, 800), ResizeMethod::Lanczos3)?
        .sharpen(1.0, 0, 50)?
        .save("small.webp")?;
    Ok(())
}
```

`FilterExt` adds the operations to `Image` as methods. Each takes the image and returns
it, so they chain. Call `clone()` first to keep the original.

The examples below are the body of a function that returns `Result<(), ImageErrors>`. They
need these imports, and those they show:

```rust,prelude
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_image::image::Image;
use zune_imageprocs::FilterExt;
```

## Open images

The format is detected from the contents of the file, not its name.

```rust
let image = Image::open("photo.jpg")?;
let (width, height) = image.dimensions();
println!("{width}x{height} {:?} {:?}", image.colorspace(), image.depth());
```

From memory, or anything else that implements `BufRead + Seek`:

```rust
use zune_core::bytestream::ZCursor;
use zune_core::options::DecoderOptions;

let bytes = std::fs::read("photo.jpg")?;
let image = Image::read(ZCursor::new(&bytes), DecoderOptions::default())?;
```

### Read only the headers

This is much faster than decoding, for example to check the size of an upload.

```rust
use std::fs::File;
use std::io::BufReader;
use zune_image::utils::decode_info;

let info = decode_info(BufReader::new(File::open("photo.jpg")?)).expect("not an image");
println!("{:?} {:?}", info.dimensions(), info.image_format());
```

### Limits and other options

```rust
use zune_core::options::{DecoderOptions, JpegScale};

let options = DecoderOptions::default()
    .set_max_width(10_000) // 16384 by default
    .set_max_height(10_000)
    .set_strict_mode(true) // damaged files are errors
    .jpeg_set_scale(JpegScale::Quarter); // decode JPEGs at 1/4 size, faster than resizing
let thumbnail = Image::open_with_options("photo.jpg", options)?;
```

| Option                      | Default | What it does                                           |
|-----------------------------|---------|--------------------------------------------------------|
| `set_max_width`, `set_max_height` | 16384 | Refuse larger images                             |
| `set_strict_mode`           | `false` | Damaged files are errors, checksums included           |
| `inflate_set_limit`         | 1 GiB   | The most a compressed stream may decompress to         |
| `png_set_decode_animated`, `gif_set_decode_animated`, `jxl_set_decode_animated` | `true` | Decode every frame, or only the first |
| `png_set_strip_to_8bit`     | `false` | Decode 16-bit PNGs to 8 bits                           |
| `png_set_add_alpha_channel` | `false` | Give PNGs without alpha an opaque one                  |
| `jpeg_set_out_colorspace`   | RGB     | `ColorSpace::Luma` decodes straight to grayscale       |
| `jpeg_set_scale`            | none    | Decode at 1/8 to 7/8 of the size                       |
| `jpeg_set_max_scans`        | 100     | The most scans a progressive JPEG may have             |

## Save images

The extension picks the format. If the format cannot store the image's depth or
colorspace, a converted copy is saved.

```rust
use zune_core::options::EncoderOptions;
use zune_image::codecs::ImageFormat;

let image = Image::open("photo.jpg")?;

image.save("copy.png")?;
image.save_to("no-extension", ImageFormat::PNG)?;
image.save_with_options("copy.jpg", EncoderOptions::default().set_quality(90))?;

// into memory
let png: Vec<u8> = image.write_to_vec(ImageFormat::PNG)?;
let jpeg = image.write_to_vec_with_options(
    ImageFormat::JPEG,
    EncoderOptions::default()
        .set_quality(75)
        .set_jpeg_encode_progressive(true)
        .set_strip_metadata(true),
)?;
```

| Option                              | Default    | Used by                                    |
|-------------------------------------|------------|--------------------------------------------|
| `set_quality`                       | 80         | JPEG, 1 to 100                             |
| `set_effort`                        | 4          | GIF, TIFF, JPEG XL                         |
| `set_num_threads`                   | 4          | TIFF, JPEG XL                              |
| `set_strip_metadata`                | `false`    | JPEG, PNG, WebP, TIFF                      |
| `set_jpeg_encode_progressive`       | `false`    | JPEG                                       |
| `set_jpeg_optimized_huffman_tables` | `false`    | JPEG: smaller files, slower                |
| `set_png_compression_level`         | `Balanced` | PNG, from `NoCompression` to `High`        |
| `set_gif_dither`                    | `false`    | GIF, for images of more than 256 colors    |
| `set_intensity_target`              | none       | JPEG XL: how bright white is, in nits      |

`ImageFormat::has_encoder` and `has_decoder` tell what a format supports; see the
[table of formats](README.md#formats).

## Work with pixels

Create images from interleaved pixels, from a function, or filled with a value:

```rust
let pixels: Vec<u8> = vec![255, 0, 0, /**/ 0, 255, 0]; // a red and a green pixel
let from_pixels = Image::from_u8(&pixels, 2, 1, ColorSpace::RGB);

// 16-bit and float images: from_u16 and from_f32
let white = Image::fill(1.0_f32, ColorSpace::RGB, 640, 480);

let gradient = Image::from_fn::<u8, _>(256, 64, ColorSpace::Luma, |_y, x, pixel| {
    pixel[0] = x as u8;
});
```

These panic if the number of pixels does not match the size.

Get them back, one `Vec` per frame:

```rust
let image = Image::open("photo.jpg")?;

let interleaved: Vec<Vec<u8>> = image.flatten_frames::<u8>(); // the type must match the depth
let first_frame = &interleaved[0];
assert_eq!(first_frame.len(), image.width() * image.height() * 3);
```

Images are stored as one array per channel, which you can read or change directly:

```rust
let mut image = Image::open("photo.jpg")?;
let red = image.channels_mut(false).swap_remove(0);
for sample in red.reinterpret_as_mut::<u8>()? {
    *sample /= 2;
}
```

## Depth and colorspace

Samples always use the full range of their type, whatever the file had.

| `BitDepth`  | Rust type | Black to white                          |
|-------------|-----------|-----------------------------------------|
| `Eight`     | `u8`      | 0 to 255                                |
| `Sixteen`   | `u16`     | 0 to 65535                              |
| `Float32`   | `f32`     | 0.0 to 1.0, and above for HDR images    |

Images keep the depth of their file until you convert them:

```rust
let mut image = Image::open("photo.jpg")?;
image.convert_depth(BitDepth::Sixteen)?;
image.convert_color(ColorSpace::Luma)?; // grayscale
image.save("gray.png")?; // a 16-bit grayscale PNG
```

Images with other numbers of channels, such as satellite bands, use
`ColorSpace::MultiBand`.

## Resize, crop and rotate

```rust
use zune_imageprocs::resize::{ResizeDimensions, ResizeMethod};

let image = Image::open("photo.jpg")?; // 388 x 477

let exact = image.clone().resize(ResizeDimensions::Exact(200, 200), ResizeMethod::Lanczos3)?;
let wide = image.clone().resize(ResizeDimensions::WidthOnly(100), ResizeMethod::Lanczos3)?;
assert_eq!(wide.dimensions(), (100, 123));
```

| `ResizeDimensions`     | The result                                                         |
|------------------------|--------------------------------------------------------------------|
| `Exact(w, h)`          | That size, stretching the image if needed                          |
| `FitWithin(w, h)`      | As large as fits in the box                                        |
| `Fill(w, h)`           | As small as covers the box; crop it afterwards to get exactly that size |
| `ShrinkToFit(w, h)`    | Like `FitWithin`, but never enlarges: use it for thumbnails        |
| `EnlargeToFit(w, h)`   | Like `FitWithin`, but never shrinks                                |
| `WidthOnly(w)`, `HeightOnly(h)` | One side, the other keeps the aspect ratio                |
| `Percentage(w, h)`     | Percent of the current size                                        |
| `Area(pixels)`         | About that many pixels in total                                    |

`Lanczos3` suits most photos. `Mitchell` has less ringing, `Bilinear` is fast, `Box`
averages, and `Nearest` keeps pixel art sharp. The others are `Lanczos2`, `Bicubic`,
`CatmullRom`, `BSpline`, `Hermite` and `Sinc`.

```rust
use zune_imageprocs::affine::AffineTransform;
use zune_imageprocs::flip::FlipDirection;
use zune_imageprocs::mirror::MirrorMode;
use zune_imageprocs::pad::{Pad, PadMethod};

let image = Image::open("photo.jpg")?;

let cropped = image.clone().crop(200, 100, 50, 60)?; // width, height, x, y
let upright = image.clone().auto_orient()?; // as the EXIF orientation says
let flipped = image.clone().flip(FlipDirection::Horizontal)?;
let mirrored = image.clone().mirror(MirrorMode::West)?; // the left half, reflected
let transposed = image.clone().transpose()?;

// clockwise, in degrees; the second number fills the corners, 0.0 (black) to 1.0
let turned = image.clone().rotate(90.0, 0.0)?;
let tilted = image.clone().rotate(12.5, 1.0)?;

// a white border, 20 pixels at the sides and 10 at the top and bottom
let framed = image.clone().pad(Pad::new(20, 10, PadMethod::Constant).with_fill(1.0))?;
let trimmed = framed.trim(0.05)?; // cut it away again, with some tolerance

// transforms combine; the last one is applied first
let shear_then_scale = AffineTransform::scale(2.0, 2.0).then(&AffineTransform::shear(0.2, 0.0));
let transformed = image.affine_transform(shear_then_scale)?;
```

## Filters

```rust
use zune_imageprocs::spatial_ops::SpatialOperations;

let image = Image::open("photo.jpg")?;

let blurred = image.clone().gaussian_blur(3.0)?; // sigma
let boxed = image.clone().box_blur(5)?; // radius
let denoised = image.clone().median_blur(2)?; // radius
let smoothed = image.clone().bilateral_filter(9, 50.0, 50.0)?; // keeps edges
let sharp = image.clone().sharpen(1.5, 0, 80)?; // sigma, threshold, percentage

let edges = image.clone().sobel()?;
let more_edges = image.clone().scharr()?;
let dilated = image.clone().spatial(1, SpatialOperations::Maximum)?; // Minimum erodes

// a 3x3, 5x5 or 7x7 kernel; results are multiplied by the last argument
let emboss = vec![-2.0, -1.0, 0.0, -1.0, 1.0, 1.0, 0.0, 1.0, 2.0];
let embossed = image.convolve(emboss, 1.0)?;
```

The median, bilateral and spatial filters work on 8 and 16-bit images. Convert float
images first.

## Tone and color

```rust
use zune_imageprocs::threshold::ThresholdMethod;
use zune_imageprocs::transfer_curve::{ConversionType, TransferFunction};

let image = Image::open("photo.jpg")?;

let brighter = image.clone().exposure(1.5, 0.0)?; // multiply by 1.5, black point 0
let lifted = image.clone().brighten(0.1)?; // add 10%, from -1.0 to 1.0
let contrasty = image.clone().contrast(30.0)?; // -255.0 to 255.0
let stretched = image.clone().stretch_contrast(20.0, 230.0)?; // in the range of the depth
let gamma = image.clone().gamma(2.2)?;
let vivid = image.clone().hsv_adjust(0.0, 1.4, 1.0)?; // hue in degrees, saturation, lightness
let negative = image.clone().invert()?;

let mut gray = image.clone();
gray.convert_color(ColorSpace::Luma)?;
let bilevel = gray.threshold(128.0, ThresholdMethod::Binary)?;

// rows are the red, green, blue and alpha that come out, columns those that go in and an offset
let sepia = image.clone().color_matrix([
    [0.393, 0.769, 0.189, 0.0, 0.0],
    [0.349, 0.686, 0.168, 0.0, 0.0],
    [0.272, 0.534, 0.131, 0.0, 0.0],
    [0.000, 0.000, 0.000, 1.0, 0.0],
])?;

// a math expression for every sample (0.0 to 1.0), or those of one channel
let darker = image.clone().fx("val * 0.8")?;
let warm = image.clone().fx("r: r * 1.1")?;

let linear = image.transfer_curve(TransferFunction::Srgb, ConversionType::GammaToLinear)?;
```

`hald_clut` applies a Hald color lookup table, an image such as film simulations come as:

```rust
let lut = Image::open("lut.png")?;
let styled = Image::open("photo.jpg")?.hald_clut(&lut)?;
```

## Combine images

Images have to have the same depth and colorspace. The image drawn is only borrowed, so
one watermark can go on any number of images.

```rust
use zune_imageprocs::composite::{CompositeMethod, Gravity};

let mut photo = Image::open("photo.jpg")?;
photo.convert_color(ColorSpace::RGBA)?;
let logo = Image::open("logo.png")?; // RGBA

let marked = photo.clone().composite_gravity(&logo, CompositeMethod::Over, Gravity::BottomRight)?;
let placed = photo.composite(&logo, CompositeMethod::Multiply, (10, 20))?; // at x, y
```

`CompositeMethod` has the Porter-Duff operators (`Over`, `SrcIn`, `DstOut`, `Xor`, ...) and
the blend modes (`Multiply`, `Screen`, `Overlay`, `SoftLight`, `Difference`, ...).

```rust
use zune_image::traits::OperationsTrait;
use zune_imageprocs::append::AppendDirection;
use zune_imageprocs::average::AverageSequence;
use zune_imageprocs::smush::SmushDirection;
use zune_imageprocs::ssim::ssim;

let a = Image::open("photo.jpg")?;
let b = Image::open("other.jpg")?;

let mixed = a.clone().blend(&b, 0.25)?; // 25% of b
let side_by_side = a.clone().append(&[b.clone()], AppendDirection::Horizontal)?;
let with_gap = a.clone().smush(&[b.clone()], SmushDirection::Vertical, 10)?;

let (_per_channel, similarity) = ssim(&a, &b)?; // 1.0 if they are identical

// several exposures of one scene, to reduce noise
let mut exposures = vec![a, b];
AverageSequence::new().execute_multiple(&mut exposures)?;
let average = exposures.remove(0);
```

## Draw shapes and text

This needs features of `zune-imageprocs`: `draw` for shapes, `text` for text and MVG, and
`system-fonts` to find installed fonts by name.

```rust
use zune_imageprocs::composite::Gravity;
use zune_imageprocs::draw::text::TextStyle;
use zune_imageprocs::draw::{svg_path, Paint, Shape, Style};

let red = [1.0, 0.0, 0.0, 1.0]; // red, green, blue, alpha
let caption = TextStyle { size: 32.0, gravity: Some(Gravity::Bottom), ..TextStyle::default() };

let mut image = Image::open("photo.jpg")?
    .draw(Shape::Rectangle((20.0, 20.0), (180.0, 120.0)), Style::outlined(red, 4.0))?
    .draw(Shape::Circle((100.0, 70.0), 30.0), Style::filled([1.0, 1.0, 1.0, 0.5]))?
    // 12 pixels above the bottom edge
    .draw_text("A caption", (0.0, 12.0), caption, Style::filled([1.0; 4]))?
    // make a white background transparent, from the corner inwards
    .flood_fill((0, 0), Paint::NONE, 0.1)?;

// SVG paths, dashes, rotation and more are in `Shape` and `Style`
if let Some(wave) = svg_path("M 10,80 Q 95,10 180,80 T 350,80")? {
    let style = Style { dashes: vec![12.0, 6.0], ..Style::outlined(red, 3.0) };
    image = image.draw(Shape::Path(wave), style)?;
}
```

Coordinates are the centers of pixels, `(0, 0)` is the top left one.

`draw_mvg` runs a drawing in ImageMagick's language, the one its `-draw` takes:

```rust
let badge = Image::fill(255_u8, ColorSpace::RGB, 128, 128).draw_mvg(
    "fill tomato roundrectangle 8,8 119,119 24,24
     fill none stroke white stroke-width 10 stroke-linecap round
     path 'M 36,66 l 20,20 l 38,-44'",
)?;
```

An `.mvg` file has such a drawing. It is not an image format, so `Image::open` can't read
it. `Mvg::render` draws it on a new image, with the size of the `viewbox` in the file or one
that you give:

```rust
use zune_imageprocs::draw::mvg::Mvg;

let drawing = Mvg::new(std::fs::read_to_string("drawing.mvg")?);
let white = [1.0; 4];
let image = drawing.render(None, 1.0, white)?;
let large = drawing.render(None, 2.0, white)?; // twice the size
let fixed = drawing.render(Some((800, 600)), 1.0, white)?;
```

A drawing can't load images, use `Composite` for them.

For everything else [tiny-skia](https://docs.rs/tiny-skia) can do, such as smooth gradients,
draw on a `draw::Canvas` and blend it onto the image.

## Change only some channels

A mask limits every operation after it, like ImageMagick's `-channel`.

```rust
use zune_image::channel_mask::ChannelMask;

let mut image = Image::open("photo.jpg")?;
image.set_channel_mask(ChannelMask::RED.union(ChannelMask::GREEN)); // or ChannelMask::parse("RG")
let mut image = image.gaussian_blur(4.0)?; // blue stays sharp
image.set_channel_mask(ChannelMask::ALL);
```

## Animations

GIF, APNG, WebP and JPEG XL animations open with all their frames, and operations change
each of them. GIF and PNG save them.

```rust
use zune_imageprocs::resize::{ResizeDimensions, ResizeMethod};

let animation = Image::open("animation.gif")?;
println!("{} frames, loops: {:?}", animation.frames_len(), animation.metadata().loop_count());
for frame in animation.frames_ref() {
    println!("shown for {}/{} s", frame.numerator(), frame.denominator());
}

animation
    .resize(ResizeDimensions::WidthOnly(48), ResizeMethod::Lanczos3)?
    .save("small.gif")?;
```

Build one from still images of the same size, depth and colorspace:

```rust
let mut animation = Image::fill(0_u8, ColorSpace::RGB, 64, 64);
animation.frames_mut()[0].set_duration(1, 2); // half a second

for level in [80_u8, 160, 240] {
    let still = Image::fill(level, ColorSpace::RGB, 64, 64);
    let mut frame = still.frames_ref()[0].clone();
    frame.set_duration(1, 10);
    animation.push_frame(frame)?;
}
animation.metadata_mut().set_loop_count(Some(0)); // forever
animation.save("levels.png")?;
```

## Metadata and color profiles

```rust
use zune_imageprocs::color_transform::ColorProfiles;

let mut image = Image::open("photo.jpg")?;

for (tag, value) in image.metadata().exif_strings() {
    println!("{tag}: {value}");
}
println!("orientation {:?}", image.metadata().orientation());

// only embed a profile
image.metadata_mut().set_icc_chunk(std::fs::read("profile.icc")?);

// convert the pixels from the embedded profile (sRGB if there is none) and embed the new one
let p3 = image.color_transform(ColorProfiles::DisplayP3)?;
let custom = p3.icc_transform(std::fs::read("profile.icc")?)?;
```

EXIF data and the profile are written when saving, by the formats that can. Use
`EncoderOptions::set_strip_metadata` to leave them out. `metadata().exif()` gives the
fields themselves, and `exif_mut()` changes them.

## Handle errors

Everything returns `ImageErrors`, which implements `std::error::Error`:

```rust
use zune_image::errors::ImageErrors;

match Image::open("missing.jpg") {
    Ok(image) => println!("{:?}", image.dimensions()),
    Err(ImageErrors::IoError(e)) => eprintln!("cannot read the file: {e}"),
    Err(ImageErrors::ImageDecoderNotImplemented(format)) => eprintln!("no decoder for {format:?}"),
    Err(e) => eprintln!("cannot decode the image: {e}"),
}
```

## Only in Rust

A few things have no equivalent in the other languages, because they are about extending
the library or compiling it:

- **Your own operations**: implement `OperationsTrait`. Operations are values, so they can
  be stored and run later with `execute`, or on many images with `execute_multiple`.
- **Your own formats**: register a decoder, see
  [Custom decoders](../../README.md#custom-decoders).
- **`no_std`**: `zune-image` and `zune-imageprocs` work with `core` and `alloc`, see
  [Without the standard library](../../crates/zune-image/README.md#without-the-standard-library).
- **Changing EXIF fields**, with `ImageMetadata::exif_mut`. Other languages read them.
