# Using zune-image

How to open, change and save images with zune-image, from each language it supports. Every
guide has the same sections in the same order, and the examples do the same things.

| Guide                       | Package                                   | How to get it                      |
|-----------------------------|-------------------------------------------|------------------------------------|
| [Rust](rust.md)             | `zune-image`, `zune-imageprocs`           | Git, or an older release on crates.io |
| [Python](python.md)         | `zil`                                     | Build with maturin                 |
| [C](c.md)                   | `zil.h`, `libzil_c`                       | Build with cargo                   |
| [JavaScript and TypeScript](javascript.md) | `zune-image` on npm         | `npm install zune-image`           |

There is also a [command line tool](../../crates/zune-bin/README.md).

## The same program in each language

It turns a photo the right way up, makes it fit in 800 x 800 pixels, and saves it as WebP.

**Rust**

```rust
Image::open("photo.jpg")?
    .auto_orient()?
    .resize(ResizeDimensions::ShrinkToFit(800, 800), ResizeMethod::Lanczos3)?
    .save("small.webp")?;
```

**Python**

```python
image = Image.open("photo.jpg").auto_orient()
image.resize(800, 800, fit=ResizeFit.ShrinkToFit).save("small.webp")
```

**C**

```c
zil_zimg_open("photo.jpg", image, status);
zil_imgproc_auto_orient(image, status);
zil_imgproc_resize_fit(image, 800, 800, ZilFitShrink, ZilResizeLanczos3, status);
zil_zimg_write_to_disk("small.webp", image, status);
```

**JavaScript**

```js
const small = await zune(photo)
  .autoOrient()
  .resize(800, 800, { fit: "inside", withoutEnlargement: true })
  .webp()
  .toBuffer();
```

## What differs between them

|                           | Rust                        | Python                      | C                      | JavaScript                  |
|---------------------------|-----------------------------|-----------------------------|------------------------|-----------------------------|
| An operation              | Takes the image, returns it | Changes the image and returns it | Changes the image | Is recorded, and runs with `toBuffer()` |
| A copy of an image        | `image.clone()`             | `image.clone()`             | `zil_zimg_clone`       | Not needed                  |
| Order of operations       | As called                   | As called                   | As called              | [Fixed for sharp's methods](javascript.md#how-a-pipeline-runs), then as called |
| Errors                    | `Result`                    | Exceptions                  | `ZStatus`              | Exceptions, rejected promises |
| Files                     | Yes                         | Yes                         | Yes                    | No, bytes only              |
| Ranges such as thresholds | Those of the image's depth  | Those of the image's depth  | Those of the image's depth | 0 to 255                |
| Metadata when saving      | Kept                        | Kept                        | Kept                   | Left out, unless you call `keepMetadata()` |
| Images of other depths or colorspaces when combining | Error | Error                   | Error                  | Converted                   |

## Formats

| Format                  | Read | Write         | Animations | 16-bit | Float |
|-------------------------|------|---------------|------------|--------|-------|
| JPEG                    | Yes  | Yes           |            |        |       |
| PNG, APNG               | Yes  | Yes           | Read, write | Yes   |       |
| GIF                     | Yes  | Yes           | Read, write |       |       |
| WebP                    | Yes  | Lossless only | Read       |        |       |
| TIFF, BigTIFF           | Yes  | Yes           |            | Yes    | Yes   |
| JPEG XL                 | Yes  | Lossless only | Read       | Yes    | Yes   |
| HEIC, HEIF              | Yes  |               |            |        |       |
| JPEG 2000               | Yes  |               |            | Yes    |       |
| PPM, PGM, PBM, PAM, PFM | Yes  | Yes           |            | Yes    | Read  |
| Radiance HDR            | Yes  | Yes           |            |        | Yes   |
| Farbfeld                | Yes  | Yes           |            | Yes    |       |
| QOI, TGA                | Yes  | Yes           |            |        |       |
| BMP                     | Yes  |               |            |        |       |
| PSD                     | Yes  |               |            | Yes    |       |

The format of a file is found from its contents, not its name. JPEG XL images always open
as float.

## Every operation, in every language

C functions start with `zil_imgproc_` unless a longer name is given. `Rust` is the method
of `FilterExt`, or the operation to `execute`.

### Geometry

| Operation             | Rust                | Python             | C                        | JavaScript                |
|-----------------------|---------------------|--------------------|--------------------------|---------------------------|
| Resize                | `resize`            | `resize`           | `resize`, `resize_fit`   | `resize`                  |
| Crop                  | `crop`              | `crop`             | `crop`                   | `extract`                 |
| Trim a border         | `trim`              | `trim`             | `trim`                   | `trim`                    |
| Add a border          | `pad`               | `pad`              | `pad`                    | `extend`                  |
| Rotate                | `rotate`            | `rotate`           | `rotate`                 | `rotate`                  |
| Flip                  | `flip`              | `flip`             | `flip`                   | `flip`, `flop`            |
| Mirror one half       | `mirror`            | `mirror`           | `mirror`                 | `mirror`                  |
| Transpose             | `transpose`         | `transpose`        | `transpose`              | `transpose`               |
| Affine transform      | `affine_transform`, `AffineDistort` | `transform`, `affine_transform` | `affine`    | `affine`                  |
| EXIF orientation      | `auto_orient`       | `auto_orient`      | `auto_orient`            | `autoOrient`              |

### Filters

| Operation             | Rust                | Python             | C                        | JavaScript                |
|-----------------------|---------------------|--------------------|--------------------------|---------------------------|
| Gaussian blur         | `gaussian_blur`     | `gaussian_blur`    | `gaussian_blur`          | `blur`                    |
| Box blur              | `box_blur`          | `box_blur`         | `box_blur`               | `boxBlur`                 |
| Median                | `median_blur`       | `median_filter`    | `median_blur`            | `median`                  |
| Bilateral             | `bilateral_filter`  | `bilateral`        | `bilateral_filter`       | `bilateral`               |
| Sharpen               | `sharpen`           | `sharpen`          | `sharpen`                | `sharpen`                 |
| Convolve              | `convolve`          | `convolve`         | `convolve`               | `convolve`                |
| Sobel, Scharr         | `sobel`, `scharr`   | `sobel`, `scharr`  | `sobel`, `scharr`        | `sobel`, `scharr`         |
| Dilate, erode and other statistics | `spatial` | `spatial`       | `spatial`                | `spatial`, `dilate`, `erode` |

### Tone and color

| Operation             | Rust                | Python             | C                        | JavaScript                |
|-----------------------|---------------------|--------------------|--------------------------|---------------------------|
| Exposure              | `exposure`          | `exposure`         | `exposure`               | `exposure`                |
| Brightness            | `brighten`          | `brighten`         | `brighten`               | `brighten`                |
| Contrast              | `contrast`          | `contrast`         | `adjust_contrast`        | `contrast`                |
| Stretch contrast      | `stretch_contrast`  | `stretch_contrast` | `stretch_contrast`       | `stretchContrast`, `normalise` |
| Gamma                 | `gamma`             | `gamma`            | `gamma`                  | `gamma`                   |
| Hue, saturation, lightness | `hsv_adjust`   | `hsl_adjust`       | `hsv_adjust`             | `modulate`                |
| Invert                | `invert`            | `invert`           | `invert`                 | `negate`                  |
| Threshold             | `threshold`         | `threshold`        | `threshold`              | `threshold`               |
| Color matrix          | `color_matrix`      | `color_matrix`     | `color_matrix`           | `colorMatrix`, `recomb`, `linear`, `tint` |
| Math expression       | `fx`                | `fx`               | `fx`                     | `fx`                      |
| Hald lookup table     | `hald_clut`         | `hald_clut`        | `hald_clut`              | `haldClut`                |
| Transfer curve        | `transfer_curve`    | `transfer_curve`   | `transfer_curve`         | `transferCurve`           |
| Built-in color profile | `color_transform`  | `color_transform`  | `color_transform`        | `colorTransform`          |
| ICC profile           | `icc_transform`     | `icc_transform`    | `icc_transform`          | `iccTransform`            |
| Colorspace            | `convert_color`     | `convert_colorspace` | `convert_colorspace`   | `toColourspace`, `greyscale` |
| Depth                 | `convert_depth`     | `convert_depth`    | `change_depth`           | `toDepth`                 |
| Premultiply alpha     | `premultiply_alpha` | `premultiply_alpha`, `unpremultiply_alpha` | `premultiply_alpha`, `unpremultiply_alpha` | `premultiplyAlpha`, `unpremultiplyAlpha` |

### Ported from ImageMagick

They give the same pixels as ImageMagick 7, except for edges and embossing of images with
transparency.

| Operation             | Rust                | Python             | C                        | JavaScript                |
|-----------------------|---------------------|--------------------|--------------------------|---------------------------|
| Levels                | `level`, `Level::inverse` | `level`, `level(inverse=True)` | `level`  | `level`                   |
| Automatic levels      | `auto_level`        | `auto_level`       | `auto_level`             | `autoLevel`               |
| Histogram equalization | `equalize`         | `equalize`         | `equalize`               | `equalize`                |
| Find edges            | `edge`              | `edge`             | `edge`                   | `edge`                    |
| Emboss                | `emboss`            | `emboss`           | `emboss`                 | `emboss`                  |
| Remove speckles       | `despeckle`         | `despeckle`        | `despeckle`              | `despeckle`               |
| Bilateral blur        | `bilateral_blur`    | `bilateral_blur`   | `bilateral_blur`         | `bilateralBlur`           |
| Wrap around           | `roll`              | `roll`             | `roll`                   | `roll`                    |
| Insert rows and columns | `splice`          | `splice`           | `splice`                 | `splice`                  |
| Remove rows and columns | `chop`            | `chop`             | `chop`                   | `chop`                    |

### Drawing

Not in Python or C yet. In Rust it needs the features `draw`, `text` (for text and MVG)
and `system-fonts` (to find installed fonts) of `zune-imageprocs`. JavaScript has no
installed fonts: text uses the fonts given to `addFont` (in Rust, `draw::fonts::add`).

| Operation             | Rust                | JavaScript                | `zune`, `zune magick`                    |
|-----------------------|---------------------|---------------------------|------------------------------------------|
| Shapes and SVG paths  | `draw`              | `draw("...")`             | `--draw`, `-draw`                        |
| Text                  | `draw_text`         | `text`                    | `--draw "text ..."`, `-annotate`         |
| Drawings in ImageMagick's language | `draw_mvg`, `Mvg::render` for a new image | `draw`, `fromDrawing` | `--draw`, `-draw`, `drawing.mvg` as input |
| Paint an area of one color | `flood_fill`   | `draw("color ...")`       | `-floodfill`, `-draw "color ..."`        |
| Change a color        | `replace_color`     | `draw("color ... replace")` | `-opaque`, `-transparent`              |
| Fonts                 | `draw::fonts::add`  | `addFont`, `fonts`, `clearFonts` | files and installed fonts        |

### Several images

| Operation             | Rust                | Python             | C                        | JavaScript                |
|-----------------------|---------------------|--------------------|--------------------------|---------------------------|
| Draw one on another   | `composite`, `composite_gravity` | `composite` | `composite`, `composite_gravity` | `composite`  |
| Mix                   | `blend`             | `blend`            | `blend`                  | `blend`                   |
| Join                  | `append`, `smush`   | `append`, `smush`  | `append`, `smush`        | `append`, `smush`         |
| Average               | `AverageSequence`   | `zil.average`      | `average`                | `average`                 |
| Similarity (SSIM)     | `ssim::ssim`        | `ssim`             | `ssim`                   | `ssim`                    |

### Opening, saving and information

| Feature               | Rust                | Python             | C                        | JavaScript                |
|-----------------------|---------------------|--------------------|--------------------------|---------------------------|
| Decoder options       | `DecoderOptions`    | `DecoderOptions`   | `ZDecoderOptions`        | Second argument of `zune` |
| Encoder options       | `EncoderOptions`    | `EncoderOptions`   | `ZEncoderOptions`        | Arguments of `jpeg` and so on |
| Encode to memory      | `write_to_vec`      | `to_bytes`         | `zil_zimg_write_to_memory` | `toBuffer`              |
| Guess the format      | `guess_format`      | `zil.guess_format` | `zil_guess_format`       | `metadata`                |
| Read only the headers | `decode_info`       | `zil.read_info`    | `zil_read_headers_from_file` | `metadata`            |
| Channel mask          | `set_channel_mask`  | `set_channel_mask` | `zil_zimg_set_channel_mask` | `channelMask`          |
| Frames of an animation | `frames_ref`, `push_frame` | `frames`, `from_frames` | `zil_zimg_write_frame_to_output`, `zil_zimg_push_frame` | `page`, `fromFrames` |
| Frame delays, loops   | `set_duration`, `set_loop_count` | `set_frame_delays`, `set_loop_count` | `zil_zimg_set_frame_delay`, `zil_zimg_set_loop_count` | `delay`, `loop` |
| EXIF data             | `exif_strings`, `orientation` | `exif`, `orientation` | `zil_zimg_exif_value`, `zil_zimg_orientation` | `metadata` |
| ICC profile           | `icc_chunk`, `set_icc_chunk` | `icc_profile`, `set_icc_profile` | `zil_zimg_icc_profile`, `zil_zimg_set_icc_profile` | `metadata`, `withIccProfile` |

## On the command line

`zune` is the command line with options of its own, `zune magick` the one that takes
ImageMagick's. Both have every operation; `zune magick` calls the ones ImageMagick has no
option for `-zune-...`. `zune --help` and `zune magick -help` list them all.

| Operation             | `zune`                        | `zune magick`                            |
|-----------------------|-------------------------------|------------------------------------------|
| Resize                | `--resize`                    | `-resize`, `-scale`, `-sample`, `-thumbnail` |
| Crop, trim            | `--crop`, `--trim`            | `-crop`, `-shave`, `-trim`               |
| Add a border          | `--pad`                       | `-border`, `-extent`                     |
| Rotate, flip          | `--rotate`, `--flip`, `--flop`, `--v-flip` | `-rotate`, `-flip`, `-flop` |
| Mirror one half       | `--mirror`                    | `-zune-mirror`                           |
| Transpose             | `--transpose`                 | `-transpose`, `-transverse`              |
| Affine transform      | `--affine-transform`          | `-distort AffineProjection`, `-distort SRT`, `+distort` |
| EXIF orientation      | `--auto-orient`               | `-auto-orient`                           |
| Gaussian blur         | `--blur`                      | `-blur`, `-gaussian-blur`                |
| Box blur              | `--box-blur`, `--mean-blur`   | `-zune-box-blur`, `-statistic Mean`      |
| Median                | `--median-blur`               | `-median`, `-statistic Median`           |
| Bilateral (OpenCV's)  | `--bilateral`                 | `-zune-bilateral`                        |
| Bilateral blur        | `--bilateral-blur`            | `-bilateral-blur`                        |
| Sharpen               | `--sharpen`                   | `-sharpen`, `-unsharp`                   |
| Convolve              | `--convolve`                  | `-convolve`                              |
| Sobel, Scharr         | `--sobel`, `--scharr`         | `-zune-sobel`, `-zune-scharr`            |
| Edges, emboss, speckles | `--edge`, `--emboss`, `--despeckle` | `-edge`, `-emboss`, `-despeckle` |
| Other statistics      | `--statistic`                 | `-statistic`                             |
| Exposure              | `--exposure`                  | `-zune-exposure`                         |
| Brightness, contrast  | `--brighten`, `--contrast`    | `-zune-brighten`, `-zune-contrast`, `-brightness-contrast` |
| Levels                | `--level`, `--inverse-level`, `--stretch-contrast` | `-level`, `+level`, `-contrast-stretch`, `-normalize` |
| Automatic levels, equalization | `--auto-level`, `--equalize` | `-auto-level`, `-equalize`      |
| Gamma                 | `--gamma`                     | `-gamma`                                 |
| Hue, saturation, lightness | `--hsv-adjust`, `--huerotate`, `--saturate`, `--lightness` | `-modulate` |
| Invert, threshold     | `--invert`, `--threshold`     | `-negate`, `-threshold`                  |
| Color matrix          | `--color-matrix`              | `-color-matrix`, `-sepia-tone`           |
| Math expression       | `--fx`                        | `-fx`, `-evaluate`                       |
| Hald lookup table     | `--hald-clut`                 | `-hald-clut`                             |
| Transfer curve        | `--linearize`, `--delinearize` | `-colorspace RGB`, `-colorspace sRGB`   |
| Built-in color profile | `--color-transform`          | `-zune-color-transform`                  |
| ICC profile           | `--icc-transform`             | `-profile`                               |
| Colorspace, depth     | `--colorspace`, `--grayscale`, `--depth` | `-colorspace`, `-grayscale`, `-type`, `-depth` |
| Premultiply alpha     | `--premultiply`, `--unpremultiply` | `-alpha associate`, `-alpha disassociate` |
| Wrap around, insert, remove | `--roll`, `--splice`, `--chop` | `-roll`, `-splice`, `-chop`       |
| Draw                  | `--draw`                      | `-draw`, `-annotate`, `-floodfill`, `-opaque`, `-transparent` |
| Draw one on another   | `--composite`                 | `-composite`, `-flatten`                 |
| Mix                   | `--blend`                     | `-compose Blend -define compose:args=N -composite` |
| Join, average         | `--append`, `--smush`, `--average` | `-append`, `+append`, `-smush`, `-average` |
| Similarity (SSIM)     | `--ssim`                      | `zune magick compare -metric SSIM a b null:` |

[Some things are only in Rust](rust.md#only-in-rust): operations and formats of your own,
`no_std`, and changing EXIF fields.
