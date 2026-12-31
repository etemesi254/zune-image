# zune

The command line interface to [zune-image](https://github.com/etemesi254/zune-image):
decode, process and encode images from the terminal, using the same decoders,
encoders and image operations as the Rust library.

There are two ways to drive it:

- **Pipeline mode**, `zune -i input [operations] -o output`, with long options
  such as `--resize` and `--blur`. Operations run in the order they are written.
- **ImageMagick mode**, `zune magick ...`, which accepts ImageMagick 7 syntax
  (`-resize`, `-channel`, `\( \)`, `mogrify`, ...), so existing scripts can switch
  over with few changes.

```shell
# pipeline mode
zune -i photo.jpg --auto-orient --resize 1200x1200 --quality 85 -o small.jpg

# ImageMagick mode
zune magick photo.jpg -auto-orient -resize 1200x1200 -quality 85 small.jpg
```

## Contents

- [Installing](#installing)
- [Formats](#formats)
- [Pipeline mode](#pipeline-mode)
  - [Operations](#operations)
  - [Working with several images](#working-with-several-images)
  - [Output and encoding](#output-and-encoding)
  - [Inspecting images](#inspecting-images)
  - [Logging and other options](#logging-and-other-options)
- [ImageMagick mode](#imagemagick-mode)
- [Examples](#examples)

## Installing

### Prebuilt binaries

Releases built with [cargo-dist](https://opensource.axo.dev/cargo-dist/) include
installers and archives for Linux (x86_64, aarch64, musl), macOS (x86_64, Apple
silicon) and Windows. Pick a release that lists binaries on the
[releases page](https://github.com/etemesi254/zune-image/releases); it shows the
install commands for that release, for example:

```shell
# Linux and macOS
curl --proto '=https' --tlsv1.2 -LsSf https://github.com/etemesi254/zune-image/releases/download/<version>/zune-installer.sh | sh

# Windows (PowerShell)
powershell -ExecutionPolicy Bypass -c "irm https://github.com/etemesi254/zune-image/releases/download/<version>/zune-installer.ps1 | iex"
```

Windows also has an `.msi` installer.

### From source

You need a recent stable Rust toolchain (see `rust-version` in the workspace
`Cargo.toml`). To install the latest development version:

```shell
cargo install --locked --git https://github.com/etemesi254/zune-image zune
```

Or from a clone of the repository:

```shell
git clone https://github.com/etemesi254/zune-image
cd zune-image
cargo install --locked --path .      # installs `zune` into ~/.cargo/bin
# or just build it: the binary is target/release/zune
cargo build --release
```

## Formats

The format of an input is detected from its contents, not its extension. The
format of an output comes from its extension.

| Format       | Read | Write | Extensions                             |
|--------------|:----:|:-----:|----------------------------------------|
| JPEG         |  ✓   |   ✓   | `.jpg`, `.jpeg`                        |
| PNG          |  ✓   |   ✓   | `.png`                                 |
| GIF          |  ✓   |   ✓   | `.gif`                                 |
| TIFF         |  ✓   |   ✓   | `.tif`, `.tiff`                        |
| TGA          |  ✓   |   ✓   | `.tga`, `.icb`, `.vda`, `.vst`         |
| WebP         |  ✓   |   ✓   | `.webp`                                |
| JPEG XL      |  ✓   |   ✓   | `.jxl`                                 |
| QOI          |  ✓   |   ✓   | `.qoi`                                 |
| PPM family   |  ✓   |   ✓   | `.ppm`, `.pgm`, `.pbm`, `.pam`, `.pfm` |
| Farbfeld     |  ✓   |   ✓   | `.ff`, `.farbfeld`                     |
| Radiance HDR |  ✓   |   ✓   | `.hdr`                                 |
| BMP          |  ✓   |   ✓   | `.bmp`                                 |
| PSD          |  ✓   |       |                                        |
| HEIC         |  ✓   |       |                                        |
| JPEG 2000    |  ✓   |       |                                        |

8 bit, 16 bit and floating point images are kept at their depth through the
pipeline; an encoder that cannot store the depth converts it when writing.
Animated images such as APNG are decoded with all their frames and operations
apply to every frame, but the encoders currently write only the first frame (with
a warning).

## Pipeline mode

```text
zune -i <input> [-i <input> ...] [operations ...] -o <output> [-o <output> ...]
```

- `-i` reads an image (`-i -` reads from standard input).
- Operations run **in the order they appear on the command line**, and an
  operation can be used more than once:

  ```shell
  # crop the corner of the downscaled image (a 20x20 result) ...
  zune -i photo.jpg --resize 50% --crop 20 20 0 0 -o a.png
  # ... or downscale the cropped corner (a 10x10 result)
  zune -i photo.jpg --crop 20 20 0 0 --resize 50% -o b.png
  ```
- `-o` writes the result. An existing file is only replaced after you confirm,
  or with `-y` / `--yes`, which scripts need since they cannot answer the prompt.

`zune --help` describes every option in detail, with examples; `zune -h` gives a
summary.

### Operations

**Geometry**

| Option                              | What it does                                                                                                                                                                                                                                                                                                                                             |
|-------------------------------------|----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------|
| `--resize GEOMETRY[:METHOD]`        | Resize with ImageMagick geometry: `800x600` (fit inside), `800x600^` (fill), `800x600!` (exact), `800x600>` (only shrink), `800x600<` (only enlarge), `800`, `x600`, `50%`, `50%x75%`, `400000@` (pixel area). `METHOD` picks the filter: `lanczos`, `lanczos2`, `bilinear`, `bicubic` (default), `catmullrom`, `mitchell`, `bspline`, `hermite`, `sinc` |
| `--crop W H X Y`                    | Cut out a `W`x`H` region whose top left corner is at `X`,`Y`                                                                                                                                                                                                                                                                                             |
| `--trim [FUZZ]`                     | Cut away a border that matches the corners; `FUZZ` (0.0 to 1.0) allows colors that differ a little                                                                                                                                                                                                                                                      |
| `--roll X Y`                        | Move the image right and down (negative: left and up), wrapping around                                                                                                                                                                                                                                                                                  |
| `--splice W,H,X,Y[:COLOR]`          | Insert `W` columns at `X` and `H` rows at `Y`, white or `COLOR` (`red`, `#ff8800`, `none`, ...)                                                                                                                                                                                                                                                          |
| `--chop W H X Y`                    | Remove `W` columns from `X` and `H` rows from `Y`                                                                                                                                                                                                                                                                                                        |
| `--pad SIZE[:METHOD]`               | Add a border: `N`, `XxY` or `L,T,R,B` pixels, filled with black (or transparency), a value from 0.0 to 1.0, or `replicate`d edge pixels                                                                                                                                                                                                                  |
| `--rotate DEGREES`                  | Rotate clockwise; other angles than multiples of 90 grow the canvas                                                                                                                                                                                                                                                                                      |
| `--flip`, `--flop`                  | Mirror top to bottom (`--v-flip` is an alias), left to right                                                                                                                                                                                                                                                                                             |
| `--transpose`                       | Mirror along the top-left to bottom-right diagonal                                                                                                                                                                                                                                                                                                       |
| `--mirror north\|south\|east\|west` | Reflect one half of the image onto the other                                                                                                                                                                                                                                                                                                             |
| `--affine-transform A B C D TX TY`  | Apply a 2D affine transform                                                                                                                                                                                                                                                                                                                              |
| `--auto-orient`                     | Rotate and flip according to the EXIF orientation                                                                                                                                                                                                                                                                                                        |

**Color and tone**

| Option                                     | What it does                                                                                                                     |
|--------------------------------------------|----------------------------------------------------------------------------------------------------------------------------------|
| `--brighten V`                             | Add `V` (-1.0 to 1.0, a fraction of the full range) to every sample                                                              |
| `--contrast V`                             | Increase (positive) or decrease (negative) contrast                                                                              |
| `--exposure E[,BLACK]`                     | Multiply by `E` (2.0 is one stop brighter) after subtracting an optional black level                                             |
| `--gamma G`                                | Gamma correction                                                                                                                 |
| `--stretch-contrast LOW HIGH`              | Stretch the range `LOW..HIGH` to the full range                                                                                  |
| `--level BLACK,WHITE[,GAMMA]`              | Make `BLACK` black and `WHITE` white (fractions such as `0.1,0.9`), with an optional gamma                                       |
| `--inverse-level BLACK,WHITE[,GAMMA]`      | The opposite: black becomes `BLACK` and white `WHITE`, for less contrast                                                         |
| `--auto-level [per-channel]`               | Stretch the darkest value to black and the lightest to white, all channels together or each on its own                           |
| `--equalize [per-channel]`                 | Histogram equalization, of the brightness or of each channel                                                                     |
| `--hsv-adjust H,S,L`                       | Rotate the hue by `H` degrees and scale saturation and lightness                                                                 |
| `--huerotate`, `--saturate`, `--lightness` | The same adjustments one at a time                                                                                               |
| `--invert`                                 | Invert the colors                                                                                                                |
| `--grayscale`                              | Convert to grayscale                                                                                                             |
| `--threshold VALUE MODE`                   | Threshold with `binary`, `binary_inv`, `thresh_trunc` or `thresh_to_zero`                                                        |
| `--color-matrix MATRIX`                    | Apply a color matrix: a preset (`sepia`, `grayscale`, `saturate:1.5`, `hue-rotate:90`, ...), 9, 12, 16 or 20 numbers, or `@file` |
| `--fx EXPRESSION`                          | Apply a math expression to every pixel, e.g. `"val * 1.2"` or `"r: r * 1.3"`                                                     |
| `--colorspace NAME`                        | Convert to another colorspace (`RGB`, `RGBA`, `Luma`, `HSL`, `HSV`, `CMYK`, `YCbCr`, ...)                                        |
| `--depth 8\|16`                            | Change the bit depth                                                                                                             |
| `--linearize [TF]`, `--delinearize [TF]`   | Convert between gamma encoded and linear light (`srgb` by default, also `rec709`, `pq`, `hlg`, ...)                              |
| `--color-transform PROFILE`                | Convert using the embedded ICC profile to `rgb` (sRGB), `adobe-rgb`, `display-p3`, `bt-2020` or `dci-p3`                         |
| `--icc-transform FILE`                     | Convert from the embedded ICC profile (sRGB if there is none) to the one in `FILE`, and embed it                                 |
| `--premultiply`, `--unpremultiply`         | Multiply the color channels by alpha, or undo it                                                                                 |

**Filters**

| Option                                    | What it does                                                                                                                      |
|-------------------------------------------|-----------------------------------------------------------------------------------------------------------------------------------|
| `--blur SIGMA`                            | Gaussian blur                                                                                                                     |
| `--box-blur RADIUS`, `--mean-blur RADIUS` | Box blur, mean filter                                                                                                             |
| `--median-blur RADIUS`                    | Median filter, good against salt-and-pepper noise                                                                                 |
| `--bilateral D,SIGMA_COLOR,SIGMA_SPACE`   | Edge-preserving smoothing, OpenCV's filter on each channel                                                                        |
| `--bilateral-blur W[,H[,I,S]]`            | Edge-preserving smoothing by the brightness of whole pixels, as ImageMagick's `-bilateral-blur`; fast for large windows           |
| `--edge RADIUS`, `--emboss RADIUS[,SIGMA]` | Find edges (flat areas become black), make the image look raised                                                                 |
| `--despeckle`                             | Reduce speckle noise while keeping edges                                                                                          |
| `--sharpen SIGMA THRESHOLD PERCENTAGE`    | Unsharp mask                                                                                                                      |
| `--convolve KERNEL`                       | 3x3, 5x5 or 7x7 kernel: a preset (`sharpen`, `edge`, `emboss`, `gaussian5`, ...), numbers with an optional `/DIVISOR`, or `@file` |
| `--statistic RADIUS STAT`                 | Replace each pixel with a statistic of its neighbourhood                                                                          |
| `--sobel`, `--scharr`                     | Edge detection                                                                                                                    |

**Drawing**

| Option                                    | What it does                                                                                                                      |
|-------------------------------------------|-----------------------------------------------------------------------------------------------------------------------------------|
| `--draw MVG\|@FILE`                       | Draw shapes, paths and text in ImageMagick's drawing language, e.g. `"fill red circle 50,50 50,10"`, or from a file               |

### Working with several images

Every `-i` pushes an image onto a stack, and most operations apply to every image
on it. A few operations combine images instead:

| Option                          | What it does                                                                                                                                                  |
|---------------------------------|---------------------------------------------------------------------------------------------------------------------------------------------------------------|
| `--append horizontal\|vertical` | Join the images side by side or top to bottom                                                                                                                 |
| `--smush OFFSET[:v]`            | Like append, with a gap (positive) or overlap (negative) between images                                                                                       |
| `--composite METHOD[:POSITION]` | Draw the last image onto the one before it, with `Over`, `Multiply`, `Screen`, `SrcIn`, ...; `POSITION` is `x,y` or `center`, `top-left`, `bottom-right`, ... |
| `--blend ALPHA`                 | Mix the last two images, 0.0 keeps the first and 1.0 the second                                                                                               |
| `--hald-clut`                   | Color grade the first image with the Hald CLUT image after it                                                                                                 |
| `--average`                     | Average all images into one, e.g. to reduce noise across exposures                                                                                            |
| `--ssim`                        | Print the structural similarity of the last two images (1.0 means identical); the images are unchanged                                                        |
| `--swap A B`                    | Swap two images on the stack                                                                                                                                  |

```shell
zune -i left.png -i right.png --append horizontal -o both.png
zune -i photo.png -i logo.png --composite Over:bottom-right -o watermarked.png
zune -i original.png -i compressed.jpg --ssim
```

Images combined this way must have the same depth and colorspace.

### Output and encoding

- The output format comes from the file extension (see [Formats](#formats)).
- `-o -` writes to standard output; give the format with `--output-format`
  (`jpeg`, `png`, `gif`, `tiff`, `tga`, `bmp`, `webp`, `jxl`, `qoi`, `ppm`, `farbfeld` or `hdr`).
- `-o` can be given more than once to write the same result in several formats.
- Each output holds one image: if several images are still on the stack, combine
  them first (for example with `--append`).

| Option               | What it does                                                                                    |
|----------------------|-------------------------------------------------------------------------------------------------|
| `--quality 0-100`    | Quality for lossy formats such as JPEG and WebP (default 80)                                    |
| `--effort N`         | Speed and size trade-off for encoders that support it, higher is smaller but slower (default 4). PNG: 0 uncompressed, 1-2 fastest, 3 fast, 4-6 balanced, 7+ smallest |
| `--progressive`      | Progressive encoding (JPEG)                                                                     |
| `--strip`            | Drop metadata (EXIF, ICC profiles, ...)                                                         |
| `--encode-threads N` | Threads for encoders that use them (default 4)                                                  |

```shell
zune -i photo.png --quality 90 --progressive --strip -o web.jpg
zune -i photo.png -o photo.webp -o photo.jxl
cat photo.png | zune -i - --resize 50% -o - --output-format webp > small.webp
```

### Inspecting images

`--probe` prints the dimensions, colorspace, depth, format and metadata (EXIF,
transfer characteristics, ...) of each input as JSON, without decoding the pixels
or doing anything else:

```shell
zune -i photo.jpg --probe
```

```json
{
  "file": "photo.jpg",
  "length": 87243,
  "metadata": {
    "width": 388,
    "height": 477,
    "colorspace": "YCbCr",
    "depth": "Eight",
    "format": "JPEG",
    "exif": { "Orientation": "row 0 at top and column 0 at left", "...": "..." }
  }
}
```

`--view` opens the result in your default image viewer after the operations run.

### Logging and other options

| Option                                   | What it does                                                                    |
|------------------------------------------|---------------------------------------------------------------------------------|
| `--warn`, `--info`, `--debug`, `--trace` | Log more: `--info` shows the decoding options and timings, `--trace` everything |
| `--no-log`                               | Log nothing                                                                     |
| `--strict`                               | Treat most decoder warnings as errors                                           |
| `--safe`                                 | Avoid `unsafe` code paths where possible (for debugging)                        |
| `--max-width N`, `--max-height N`        | Refuse larger images (default 37268)                                            |
| `--mmap no\|auto\|always`                | Whether inputs are memory mapped, which keeps memory use low for large files    |
| `--jpeg-grayscale`                       | Decode JPEG images as grayscale                                                 |
| `--png-ignore-crc`                       | Ignore PNG checksum errors                                                      |
| `--hevc-software-decode`                 | Decode HEIC with the built-in decoder instead of the system one on macOS        |

## ImageMagick mode

`zune magick` reads ImageMagick 7 command lines, so scripts written for `magick`
(or ImageMagick 6's `convert`) mostly work unchanged:

```shell
zune magick photo.jpg -auto-orient -resize 1200x1200 -quality 85 out.jpg
zune magick a.png b.png +append side-by-side.png
zune magick bg.png \( logo.png -resize 20% \) -gravity southeast -geometry +10+10 -composite out.png
zune magick -size 800x600 xc:white logo.png -gravity center -composite card.png
zune magick photo.png -channel G -blur 0x4 +channel green-blur.png

# edit files in place, or write the results elsewhere
zune magick mogrify -resize 50% *.jpg
zune magick mogrify -format png -path out/ -trim *.jpg

# information about images
zune magick identify photo.jpg
zune magick photo.jpg -format "%wx%h %[fx:mean]\n" info:

# how different two images are: (1 - SSIM) / 2, and exit code 1 if they differ
zune magick compare -metric SSIM original.png compressed.jpg null:

# an animated GIF, 20/100 s per frame, played three times, and its frames as PNGs
zune magick -delay 20 frame*.png -loop 3 animation.gif
zune magick animation.gif frame%03d.png
```

As in ImageMagick, commands run from left to right: files are read where they
appear, operators apply to every image read so far, settings such as `-gravity`
and `-channel` apply to the operators after them, and `\( \)` starts a separate
list of images.

`zune magick -help` lists every supported option. Options that are not listed give
an error rather than being ignored, and those that behave differently from
ImageMagick are marked with a note explaining the difference.

zune operations that ImageMagick has no option for are there too, named `-zune-...`:
`-zune-bilateral`, `-zune-box-blur`, `-zune-brighten`, `-zune-color-transform`,
`-zune-contrast`, `-zune-exposure`, `-zune-mirror`, `-zune-scharr` and `-zune-sobel`.

```shell
zune magick photo.jpg -zune-exposure 1.5 -zune-sobel edges.png
```

Behaviour is checked against ImageMagick 7: the test suite runs the same commands
through both and compares the pixels (see `src/magick/tests.rs`; set
`ZUNE_REQUIRE_IMAGEMAGICK=1` to make the comparison mandatory).

## Examples

Thumbnails for the web, keeping the aspect ratio and only shrinking larger images:

```shell
zune -i photo.jpg --auto-orient --resize "800x800>" --strip --quality 82 -o thumb.jpg
```

Resize in linear light, which avoids darkened edges on high contrast detail:

```shell
zune -i photo.png --linearize --resize 50%:lanczos --delinearize -o half.png
```

Boost saturation by working in HSL:

```shell
zune -i photo.jpg --colorspace HSL --fx "s: s * 1.3" --colorspace RGB -o vivid.jpg
```

A vignette:

```shell
zune -i photo.jpg --fx "val * (1.0 - sqrt((i - w/2)^2 + (j - h/2)^2) / w)" -o vignette.jpg
```

Denoise by averaging several exposures of the same scene:

```shell
zune -i shot1.png -i shot2.png -i shot3.png --average -o clean.png
```

Color grade with a Hald CLUT:

```shell
zune -i photo.jpg -i film.png --hald-clut -o graded.jpg
```

Convert a photo with an embedded wide-gamut ICC profile to sRGB:

```shell
zune -i wide-gamut.jpg --color-transform rgb -o srgb.png
```

## License

Licensed under any of MIT, Apache 2.0 or Zlib, at your option.
