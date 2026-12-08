## zune-imageprocs

Image processing routines for [`zune-image`](https://crates.io/crates/zune-image).

Every filter implements zune-image's `OperationsTrait`, so it runs on any `Image`
regardless of colorspace, and most support 8-bit, 16-bit and 32-bit float images.
Filters are multithreaded with [rayon](https://crates.io/crates/rayon), and hot paths
have SSE/AVX2 and NEON implementations picked at runtime.

## Usage

Add the crates to your `Cargo.toml`

```shell
cargo add zune-imageprocs zune-image zune-core
```

```toml
zune-imageprocs = "0.5"
zune-image = "0.5"
zune-core = "0.5"
```

### Running a filter

Create the filter, then call `execute` on an image.

```rust
use zune_core::colorspace::ColorSpace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::OperationsTrait;
use zune_imageprocs::exposure::Exposure;

fn main() -> Result<(), ImageErrors> {
    // a 100x100 16-bit grayscale gradient
    let mut image = Image::from_fn::<u16, _>(100, 100, ColorSpace::Luma, |y, x, pix| {
        pix[0] = ((x + y) * 300) as u16;
    });
    // double the brightness (1.0 would leave it unchanged)
    Exposure::new(2.0, 0.0).execute(&mut image)?;
    Ok(())
}
```

### Chaining filters

The `FilterExt` trait adds a method for most filters to `Image`. Each one takes
the image by value and returns it, so calls can be chained.

```rust
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_imageprocs::resize::{ResizeDimensions, ResizeMethod};
use zune_imageprocs::FilterExt;

fn main() -> Result<(), ImageErrors> {
    // opening and saving needs the matching format features on zune-image
    Image::open("input.jpg")?
        .resize(ResizeDimensions::FitWithin(800, 800), ResizeMethod::Lanczos3)?
        .contrast(15.0)?
        .sharpen(1.0, 0, 50)?
        .save("output.png")?;
    Ok(())
}
```

### Compositing and blending

`FilterExt` can also draw a second image onto the first: `composite` (at a position),
`composite_gravity` (centered or in a corner) and `blend` (uniform opacity).
All three borrow the second image, so it can be reused.

```rust
use zune_core::colorspace::ColorSpace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_imageprocs::composite::{CompositeMethod, Gravity};
use zune_imageprocs::FilterExt;

fn main() -> Result<(), ImageErrors> {
    let background = Image::fill(255_u8, ColorSpace::RGBA, 200, 200);
    let logo = Image::fill(0_u8, ColorSpace::RGBA, 50, 50);

    let image = background
        .composite_gravity(&logo, CompositeMethod::Over, Gravity::BottomRight)?
        .composite(&logo, CompositeMethod::Multiply, (10, 10))?;

    assert_eq!(image.dimensions(), (200, 200));
    Ok(())
}
```

### Operations on image stacks

Operations that take a whole stack of images (`Append`, `Smush`, `AverageSequence`,
`HaldClut`, …) run with `execute_multiple` on a `Vec<Image>`.

```rust
use zune_core::colorspace::ColorSpace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::OperationsTrait;
use zune_imageprocs::append::{Append, AppendDirection};

fn main() -> Result<(), ImageErrors> {
    let left = Image::fill(0_u8, ColorSpace::RGB, 100, 80);
    let right = Image::fill(255_u8, ColorSpace::RGB, 100, 80);

    let mut stack = vec![left, right];
    Append::new(AppendDirection::Horizontal).execute_multiple(&mut stack)?;

    assert_eq!(stack.len(), 1);
    assert_eq!(stack[0].dimensions(), (200, 80));
    Ok(())
}
```

## Filters

| Category           | Filters                                                                                                                                                        |
|--------------------|----------------------------------------------------------------------------------------------------------------------------------------------------------------|
| Geometry           | `Resize` (Lanczos, bicubic, Catmull-Rom, Mitchell, bilinear, …), `Crop`, `Rotate` (any angle), `AffineTransform`, `Flip`, `Mirror`, `Transpose`, `AutoOrient`¹ |
| Blur & sharpen     | `Blur` (fast gaussian), `BoxBlur`, `MedianBlur`, `BilateralFilter`, `Sharpen` (unsharp mask), `Convolve` (3×3, 5×5, 7×7 kernels)                               |
| Tone & color       | `Brighten`, `Contrast`, `StretchContrast`, `Exposure`, `Gamma`, `HsvAdjust`, `Invert`, `Threshold`, `ColorMatrix`, `TransferCurve`, `ColorTransform`², `Fx`³   |
| Edges & statistics | `Sobel`, `Scharr`, `SpatialOps` (min, max, mean, gradient, contrast)                                                                                           |
| Alpha              | `PremultiplyAlpha`                                                                                                                                             |
| Multiple images    | `Composite` (Porter-Duff operators and blend modes), `Blend`, `Append`, `Smush`, `AverageSequence`, `HaldClut`, `SsimDetection`, `Swap`                        |

¹ needs the `exif` feature, ² needs `cms`, ³ needs `fx`

Each filter lives in a module named after it (e.g. `zune_imageprocs::median::MedianBlur`).
See the [API docs](https://docs.rs/zune-imageprocs) for parameters and examples.

`Resize` and `AffineTransform` resample in linear light, premultiplying alpha
where needed, and convert back afterwards.

## Features

| Feature                         | Default | Description                                                                                      |
|---------------------------------|---------|--------------------------------------------------------------------------------------------------|
| `std`                           | yes     | The standard library. Without it the crate is `no_std` (see below)                               |
| `threads`                       | yes     | Multithreaded filters. Turn off for targets without threads (e.g. `wasm32-unknown-unknown`)      |
| `sse2`, `sse3`, `sse41`, `avx2` | yes     | x86 SIMD code paths, picked at runtime from what the CPU supports                                |
| `cms`                           | yes     | `ColorTransform`: ICC profile conversion via [moxcms](https://crates.io/crates/moxcms)           |
| `fx`                            | yes     | `Fx`: per-pixel math expressions via [exmex](https://crates.io/crates/exmex)                     |
| `exif`                          | no      | `AutoOrient`: rotate the image based on its EXIF orientation                                     |
| `log`                           | no      | Trace logging through the `log` crate                                                            |
| `portable-simd`                 | no      | Routines written with [portable simd](https://github.com/rust-lang/portable-simd). Needs nightly |
| `benchmarks`                    | no      | Built-in benchmarks. Needs nightly                                                               |

`threads`, `cms`, `fx` and `exif` need the standard library, so they turn on `std`.

### Without the standard library

With `default-features = false`, zune-imageprocs is `no_std` and needs only `core`
and `alloc`, like zune-image without its `std` feature:

```toml
zune-imageprocs = { version = "0.5", default-features = false, features = ["sse2", "sse41", "avx2"] }
```

Every operation except `ColorTransform` (`cms`), `Fx` (`fx`) and EXIF orientation
(`exif`) is available. Operations run on one thread, SIMD paths are chosen from the
target features the crate is compiled with, and float functions come from
[libm](https://crates.io/crates/libm) through `num-traits`.

## Benchmarks

Most routines have benchmarks, which need a nightly compiler:

```shell
cargo +nightly bench --features=benchmarks
```

## License

Licensed under any of MIT, Apache-2.0 or Zlib, at your option.
