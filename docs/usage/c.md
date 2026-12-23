# Using zune-image from C

[Overview](README.md) · [Rust](rust.md) · [Python](python.md) · **C** · [JavaScript](javascript.md)

- [Install](#install)
- [Quick start](#quick-start)
- [Conventions](#conventions)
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

## Install

Build the library with [Rust](https://rustup.rs):

```shell
git clone https://github.com/etemesi254/zune-image
cd zune-image
cargo build --release -p zune-capi
```

This makes a shared and a static library in `target/release`: `libzil_c.so` and
`libzil_c.a` on Linux, `libzil_c.dylib` and `libzil_c.a` on macOS. The header is
`crates/zune-capi/include/zil.h`.

```shell
# shared
cc app.c -I crates/zune-capi/include -L target/release -lzil_c -o app
LD_LIBRARY_PATH=target/release ./app   # DYLD_LIBRARY_PATH on macOS

# static, on Linux
cc app.c -I crates/zune-capi/include target/release/libzil_c.a -lgcc_s -lpthread -lm -ldl -o app
```

`RUSTFLAGS="--print native-static-libs" cargo build --release -p zune-capi` prints the
system libraries that static linking needs on your platform. For Windows, see the
[zune-capi README](../../crates/zune-capi/README.md).

From C++, include the header inside `extern "C" { }`.

## Quick start

```c
#include <stdio.h>
#include <zil.h>

int main(void) {
    ZStatus *status = zil_status_new();
    ZImage *image = zil_zimg_new();

    zil_zimg_open("photo.jpg", image, status);
    zil_imgproc_auto_orient(image, status);
    zil_imgproc_resize_fit(image, 800, 800, ZilFitShrink, ZilResizeLanczos3, status);
    zil_imgproc_sharpen(image, 1.0f, 0, 50, status);
    zil_zimg_write_to_disk("small.webp", image, status);

    int failed = !zil_status_ok(status);
    if (failed) {
        fprintf(stderr, "error: %s\n", zil_status_message(status));
    }
    zil_zimg_free(image);
    zil_status_free(status);
    return failed;
}
```

## Conventions

- **Names**: functions that work on an image start with `zil_zimg_`, and operations with
  `zil_imgproc_`. Types start with `Z`, and enum values with `Zil`.
- **Operations change the image** they are given. Copy it first with `zil_zimg_clone` to
  keep the original.
- **Errors** are written to a `ZStatus`. Success leaves it alone, so you can make several
  calls and check once, as above; the message is that of the last error. Calls after an
  error still run, so check before anything that must not happen, such as overwriting a
  file.
- **Memory**: every pointer the library gives you has to be freed.

| Got from                                               | Free with                    |
|--------------------------------------------------------|------------------------------|
| `zil_zimg_new`, `zil_zimg_clone`, `zil_zimg_from_*`, `zil_zimg_fill`, `zil_imgproc_average` | `zil_zimg_free` |
| `zil_status_new`                                       | `zil_status_free`            |
| `zil_decoder_options_new`, `zil_encoder_options_new`   | `zil_decoder_options_free`, `zil_encoder_options_free` |
| `zil_imread`, `zil_imdecode`, `zil_zimg_write_to_memory`, and strings (`char *`) | `zil_free` |
| `zil_status_message`, `zil_zimg_icc_profile`           | Nothing: they belong to the status or image |

The examples below are the body of a function where `image` is an opened `photo.jpg` and
`status` is a new status, and leave out most checks.

## Open images

The format is detected from the contents of the file, not its name.

```c
ZImage *photo = zil_zimg_new();
zil_zimg_open("photo.jpg", photo, status);
if (zil_status_ok(status)) {
    printf("%zux%zu, %zu channels\n", zil_zimg_width(photo, status),
           zil_zimg_height(photo, status), zil_zimg_channels(photo));
}
zil_zimg_free(photo);
```

`zil_zimg_read_from_memory` opens an image from its bytes in memory.

If all you need is the pixels, `zil_imread` returns them without a `ZImage`.
`zil_imdecode` is the same from memory, and `zil_imread_into` and `zil_imdecode_into` write
to a buffer of yours.

```c
size_t width, height, channels;
enum ZImageDepth depth;

const uint8_t *pixels =
    (const uint8_t *)zil_imread("photo.jpg", &width, &height, &depth, &channels, status);
if (pixels != NULL) {
    // interleaved; the value of depth is the size of a sample in bytes
    size_t size = width * height * channels * depth;
    printf("%zu bytes, the first pixel is %d %d %d\n", size, pixels[0], pixels[1], pixels[2]);
    zil_free((void *)pixels);
}
```

### Read only the headers

This is much faster than decoding, for example to check the size of an upload.
`zil_read_headers_from_memory` is the same from memory.

```c
ZImageMetadata info;
if (zil_read_headers_from_file("photo.jpg", &info, status) == 1) {
    printf("%ux%u\n", info.width, info.height);
}
```

### Limits and other options

```c
ZDecoderOptions *options = zil_decoder_options_new();
zil_decoder_options_set_max_dimensions(options, 10000, 10000); // 16384 by default
zil_decoder_options_set_strict(options, true);                 // damaged files are errors
zil_decoder_options_set_jpeg_scale(options, ZilJpegQuarter);   // faster than resizing

ZImage *thumbnail = zil_zimg_new();
zil_zimg_open_with_options("photo.jpg", thumbnail, options, status);

zil_zimg_free(thumbnail);
zil_decoder_options_free(options); // or use them for more images first
```

| `zil_decoder_options_set_...` | Default  | What it does                                          |
|-------------------------------|----------|-------------------------------------------------------|
| `max_dimensions`              | 16384    | Refuse larger images                                  |
| `strict`                      | `false`  | Damaged files are errors, checksums included          |
| `inflate_limit`               | 1 GiB    | The most a compressed stream may decompress to        |
| `decode_animated`             | `true`   | Decode every frame of an animation, or only the first |
| `png_strip_to_8bit`           | `false`  | Decode 16-bit PNGs to 8 bits                          |
| `png_add_alpha`               | `false`  | Give PNGs without alpha an opaque one                 |
| `jpeg_colorspace`             | `ZilRGB` | `ZilLuma` decodes straight to grayscale               |
| `jpeg_scale`                  | full     | Decode at 1/8 to 7/8 of the size                      |
| `jpeg_max_scans`              | 100      | The most scans a progressive JPEG may have            |

## Save images

The extension picks the format. If the format cannot store the image's depth or
colorspace, a converted copy is saved.

```c
zil_zimg_write_to_disk("copy.png", image, status);
zil_zimg_write_to_disk_with_format("no-extension", image, ZilPNG, status);

ZEncoderOptions *options = zil_encoder_options_new();
zil_encoder_options_set_quality(options, 90);
zil_encoder_options_set_jpeg_progressive(options, true);
// ZilUnknownFormat: use the extension
zil_zimg_write_to_disk_with_options("copy.jpg", image, ZilUnknownFormat, options, status);

// into memory
size_t size;
uint8_t *jpeg = zil_zimg_write_to_memory(image, ZilJPEG, options, &size, status);
if (jpeg != NULL) {
    printf("%zu bytes\n", size);
    zil_free(jpeg);
}
zil_encoder_options_free(options);
```

| `zil_encoder_options_set_...` | Default          | Used by                                 |
|-------------------------------|------------------|-----------------------------------------|
| `quality`                     | 80               | JPEG, 1 to 100                          |
| `effort`                      | 4                | GIF, TIFF, JPEG XL                      |
| `num_threads`                 | 4                | TIFF, JPEG XL                           |
| `strip_metadata`              | `false`          | JPEG, PNG, WebP, TIFF                   |
| `jpeg_progressive`            | `false`          | JPEG                                    |
| `jpeg_optimize_huffman`       | `false`          | JPEG: smaller files, slower             |
| `png_compression`             | `ZilPngBalanced` | PNG, from `ZilPngNone` to `ZilPngHigh`  |
| `gif_dither`                  | `false`          | GIF, for images of more than 256 colors |
| `intensity_target`            | none             | JPEG XL: how bright white is, in nits   |

`zil_format_has_encoder` and `zil_format_has_decoder` tell what a format supports; see the
[table of formats](README.md#formats).

## Work with pixels

Create images from interleaved pixels, or filled with a value. The pixels are copied.

```c
const uint8_t pixels[] = {255, 0, 0, /**/ 0, 255, 0}; // a red and a green pixel
ZImage *two = zil_zimg_from_u8(pixels, sizeof pixels, 2, 1, ZilRGB);

ZImage *white = zil_zimg_fill(1.0f, 640, 480, ZilRGB, ZilF32);

zil_zimg_free(two);
zil_zimg_free(white);
```

`zil_zimg_from_u16` and `zil_zimg_from_f32` take the length in samples, not in bytes.
`zil_zimg_from_bands` makes images with any number of channels, such as satellite bands.

Get the pixels of an image back:

```c
size_t size = zil_zimg_get_out_buffer_size(image, status);
uint8_t *buffer = zil_malloc(size); // aligned for uint16_t and float samples too

zil_zimg_write_to_output(image, buffer, size, status);
printf("the first pixel is %d %d %d\n", buffer[0], buffer[1], buffer[2]);
zil_free(buffer);
```

## Depth and colorspace

Samples always use the full range of their type, whatever the file had.

| `ZImageDepth` | C type     | Black to white                       |
|---------------|------------|--------------------------------------|
| `ZilU8`       | `uint8_t`  | 0 to 255                             |
| `ZilU16`      | `uint16_t` | 0 to 65535                           |
| `ZilF32`      | `float`    | 0.0 to 1.0, and above for HDR images |

Images keep the depth of their file until you convert them:

```c
zil_imgproc_change_depth(image, ZilU16, status);
zil_imgproc_convert_colorspace(image, ZilLuma, status); // grayscale
zil_zimg_write_to_disk("gray.png", image, status);      // a 16-bit grayscale PNG
```

## Resize, crop and rotate

```c
ZImage *exact = zil_zimg_clone(image);
zil_imgproc_resize(exact, 200, 200, ZilResizeLanczos3, status);

ZImage *thumbnail = zil_zimg_clone(image);
zil_imgproc_resize_fit(thumbnail, 150, 150, ZilFitShrink, ZilResizeLanczos3, status);

zil_zimg_free(exact);
zil_zimg_free(thumbnail);
```

| `ZResizeFit`                  | The result                                                        |
|-------------------------------|-------------------------------------------------------------------|
| `ZilFitExact`                 | That size, stretching the image if needed                         |
| `ZilFitWithin`                | As large as fits in the box                                       |
| `ZilFitFill`                  | As small as covers the box; crop it afterwards to get exactly that size |
| `ZilFitShrink`                | Like `ZilFitWithin`, but never enlarges: use it for thumbnails    |
| `ZilFitEnlarge`               | Like `ZilFitWithin`, but never shrinks                            |
| `ZilFitWidth`, `ZilFitHeight` | One side, the other keeps the aspect ratio and its argument is ignored |
| `ZilFitPercentage`            | Percent of the current size                                       |
| `ZilFitArea`                  | About `width` pixels in total                                     |

`ZilResizeLanczos3` suits most photos. `ZilResizeMitchell` has less ringing,
`ZilResizeBilinear` is fast, `ZilResizeBox` averages, and `ZilResizeNearest` keeps pixel
art sharp.

```c
zil_imgproc_crop(image, 300, 400, 50, 60, status); // width, height, x, y
zil_imgproc_flip(image, ZilFlipHorizontal, status);
zil_imgproc_mirror(image, ZilMirrorWest, status); // the left half, reflected
zil_imgproc_transpose(image, status);

const float orange[4] = {1.0f, 0.5f, 0.0f, 1.0f}; // normalized RGBA
zil_imgproc_rotate(image, 90, NULL, status);      // clockwise
zil_imgproc_rotate(image, 12.5f, orange, status); // fills the corners

// a border: left, top, right, bottom. NULL would make it black
zil_imgproc_pad(image, 20, 10, 20, 10, ZilPadConstant, orange, status);
zil_imgproc_trim(image, 0.05f, status); // cut it away again, with some tolerance

// transforms combine as matrices, the second one is applied first
ZAffine transform = zil_affine_multiply(zil_affine_scale(2, 2), zil_affine_shear(0.2f, 0));
zil_imgproc_affine(image, transform, status);
```

`zil_affine_rotation` and `zil_affine_translation` make the other transforms.

## Filters

```c
zil_imgproc_gaussian_blur(image, 3.0f, status);          // sigma
zil_imgproc_box_blur(image, 5, status);                  // radius
zil_imgproc_median_blur(image, 2, status);               // radius
zil_imgproc_bilateral_filter(image, 9, 50, 50, status);  // keeps edges
zil_imgproc_sharpen(image, 1.5f, 0, 80, status);         // sigma, threshold, percentage
zil_imgproc_spatial(image, 1, ZilSpatialMaximum, status); // dilates; Minimum erodes

// a 3x3, 5x5 or 7x7 kernel; results are multiplied by the scale
const float emboss[9] = {-2, -1, 0, -1, 1, 1, 0, 1, 2};
zil_imgproc_convolve(image, emboss, 9, 1.0f, status);

zil_imgproc_sobel(image, status); // or zil_imgproc_scharr
```

The median, bilateral and spatial filters work on 8 and 16-bit images. Convert float
images first.

### Ported from ImageMagick

These give the same pixels as ImageMagick 7's options of the same name.

```c
zil_imgproc_level(image, 0.1, 0.9, 1.2, false, status);  // black, white, gamma; true is +level
zil_imgproc_auto_level(image, false, status);            // true: each channel on its own
zil_imgproc_equalize(image, false, status);              // of the brightness, or per channel

zil_imgproc_edge(image, 1.0, status);                    // radius
zil_imgproc_emboss(image, 1.0, 1.0, status);             // radius, sigma
zil_imgproc_despeckle(image, status);
zil_imgproc_bilateral_blur(image, 7, 7, 0, 0, status);   // window; 0 picks the sigmas

zil_imgproc_roll(image, 100, -50, status);               // wraps around
const float red[4] = {1, 0, 0, 1};
zil_imgproc_splice(image, 0, 20, 0, 0, red, status);     // 20 red rows on top, NULL for white
zil_imgproc_chop(image, 0, 20, 0, 0, status);            // and takes them away
```

## Tone and color

```c
zil_imgproc_exposure(image, 1.5f, 0, status);          // multiply by 1.5, black point 0
zil_imgproc_brighten(image, 0.1f, status);             // add 10%, from -1.0 to 1.0
zil_imgproc_adjust_contrast(image, 30, status);        // -255.0 to 255.0
zil_imgproc_stretch_contrast(image, 20, 230, status);  // in the range of the depth
zil_imgproc_gamma(image, 2.2f, status);
zil_imgproc_hsv_adjust(image, 0, 1.4f, 1.0f, status);  // hue, saturation, lightness
zil_imgproc_invert(image, status);

// rows are the red, green, blue and alpha that come out,
// columns those that go in and an offset
const float sepia[20] = {
    0.393f, 0.769f, 0.189f, 0, 0,
    0.349f, 0.686f, 0.168f, 0, 0,
    0.272f, 0.534f, 0.131f, 0, 0,
    0,      0,      0,      1, 0,
};
zil_imgproc_color_matrix(image, sepia, status);

// a math expression for every sample (0.0 to 1.0), or those of one channel
zil_imgproc_fx(image, "val * 0.8", status);
zil_imgproc_fx(image, "r: r * 1.1", status);

zil_imgproc_transfer_curve(image, ZilTransferSrgb, ZilGammaToLinear, status);

zil_imgproc_convert_colorspace(image, ZilLuma, status);
zil_imgproc_threshold(image, 128, ZilThresholdBinary, status);
```

`zil_imgproc_hald_clut` applies a Hald color lookup table, an image such as film
simulations come as:

```c
ZImage *lut = zil_zimg_new();
zil_zimg_open("lut.png", lut, status);
zil_imgproc_hald_clut(image, lut, status);
zil_zimg_free(lut);
```

## Combine images

Images have to have the same depth and colorspace. The second image is not changed.

```c
ZImage *logo = zil_zimg_new();
zil_zimg_open("logo.png", logo, status); // RGBA
zil_imgproc_convert_colorspace(image, ZilRGBA, status);

zil_imgproc_composite_gravity(image, logo, ZilCompositeOver, ZilGravityBottomRight, status);
zil_imgproc_composite(image, logo, ZilCompositeMultiply, 10, 20, status); // at x, y
zil_zimg_free(logo);
```

`ZCompositeMethod` has the Porter-Duff operators (`ZilCompositeOver`, `ZilCompositeSrcIn`,
...) and the blend modes (`ZilCompositeScreen`, `ZilCompositeSoftLight`, ...).

```c
ZImage *other = zil_zimg_new();
zil_zimg_open("other.jpg", other, status);

float similarity = zil_imgproc_ssim(image, other, status); // 1.0 if they are identical
printf("%.3f\n", similarity);

// several exposures of one scene, to reduce noise
const ZImage *exposures[] = {image, other};
ZImage *average = zil_imgproc_average(exposures, 2, status);
zil_zimg_free(average);

zil_imgproc_blend(image, other, 0.25f, status); // 25% of other

const ZImage *others[] = {other};
zil_imgproc_append(image, others, 1, ZilJoinHorizontal, status);
zil_imgproc_smush(image, others, 1, ZilJoinVertical, 10, status); // with a gap
zil_zimg_free(other);
```

## Change only some channels

A mask limits every operation after it, like ImageMagick's `-channel`.

```c
zil_zimg_set_channel_mask(image, "RG", status);
zil_imgproc_gaussian_blur(image, 4.0f, status); // blue stays sharp
zil_zimg_set_channel_mask(image, NULL, status);
```

## Animations

GIF, APNG, WebP and JPEG XL animations open with all their frames, and operations change
each of them. GIF and PNG save them.

```c
ZImage *animation = zil_zimg_new();
zil_zimg_open("animation.gif", animation, status);

size_t numerator, denominator;
zil_zimg_frame_delay(animation, 0, &numerator, &denominator, status);
printf("%zu frames, the first is shown for %zu/%zu s\n", zil_zimg_frames_len(animation),
       numerator, denominator);

// the pixels of the third frame
size_t size = zil_zimg_get_out_buffer_size(animation, status);
uint8_t *frame = zil_malloc(size);
zil_zimg_write_frame_to_output(animation, 2, frame, size, status);
zil_free(frame);

zil_imgproc_resize_fit(animation, 48, 0, ZilFitWidth, ZilResizeLanczos3, status);
zil_zimg_write_to_disk("small.gif", animation, status);
zil_zimg_free(animation);
```

Build one from still images of the same size, depth and colorspace:

```c
ZImage *animation = zil_zimg_fill(0, 64, 64, ZilRGB, ZilU8);
zil_zimg_set_frame_delay(animation, 0, 1, 2, status); // half a second

for (int level = 80; level <= 240; level += 80) {
    ZImage *still = zil_zimg_fill((float)level, 64, 64, ZilRGB, ZilU8);
    zil_zimg_push_frame(animation, still, 1, 10, status); // 1/10 s
    zil_zimg_free(still);
}
zil_zimg_set_loop_count(animation, 0); // forever
zil_zimg_write_to_disk("levels.png", animation, status);
zil_zimg_free(animation);
```

## Metadata and color profiles

```c
for (size_t i = 0; i < zil_zimg_exif_len(image); i++) {
    char *tag = zil_zimg_exif_tag(image, i);
    char *value = zil_zimg_exif_value(image, tag);
    printf("%s: %s\n", tag, value);
    zil_free(tag);
    zil_free(value);
}
printf("orientation %d\n", zil_zimg_orientation(image)); // 0 if there is none

// convert the pixels from the embedded profile (sRGB if there is none) and embed the new one
zil_imgproc_color_transform(image, ZilProfileDisplayP3, status);

size_t size;
const uint8_t *icc = zil_zimg_icc_profile(image, &size); // belongs to the image
printf("a profile of %zu bytes\n", size);

if (icc != NULL) {
    ZImage *other = zil_zimg_new();
    zil_zimg_open("other.jpg", other, status);
    zil_imgproc_icc_transform(other, icc, size, status); // convert to the same profile
    zil_zimg_free(other);
}
```

`zil_zimg_set_icc_profile` only embeds a profile, without converting pixels, and removes it
when given `NULL`. EXIF data and the profile are written when saving, by the formats that
can. Use `zil_encoder_options_set_strip_metadata` to leave them out.
