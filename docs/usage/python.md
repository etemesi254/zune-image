# Using zune-image from Python

[Overview](README.md) · [Rust](rust.md) · **Python** · [C](c.md) · [JavaScript](javascript.md)

- [Install](#install)
- [Quick start](#quick-start)
- [Open images](#open-images)
- [Save images](#save-images)
- [NumPy arrays](#numpy-arrays)
- [Depth and colorspace](#depth-and-colorspace)
- [Resize, crop and rotate](#resize-crop-and-rotate)
- [Filters](#filters)
- [Tone and color](#tone-and-color)
- [Combine images](#combine-images)
- [Change only some channels](#change-only-some-channels)
- [Animations](#animations)
- [Metadata and color profiles](#metadata-and-color-profiles)
- [Handle errors](#handle-errors)

## Install

The bindings are not on PyPI yet. Build them with [Rust](https://rustup.rs) and
[maturin](https://www.maturin.rs), inside a virtual environment:

```shell
git clone https://github.com/etemesi254/zune-image
cd zune-image/crates/zune-python
pip install maturin
maturin develop --release
```

`maturin build --release` writes a wheel to `target/wheels` instead, to install elsewhere.

The module is called `zil`, and comes with type stubs for editors and type checkers.

## Quick start

```python
import zil
from zil import Image, ResizeFit

image = Image.open("photo.jpg")
image.auto_orient().resize(800, 800, fit=ResizeFit.ShrinkToFit).sharpen(1.0, percentage=50)
image.save("small.webp")
```

### Operations change the image

An operation changes the image it is called on and returns that same image, so calls
chain. Nothing is copied implicitly: image copies use a lot of memory and can become a
hidden performance bottleneck. When you need the original as well, copy it yourself with
`clone()`:

```python
photo = Image.open("photo.jpg")
thumbnail = photo.clone().resize(200)  # photo keeps its size
photo.save("full.webp")
thumbnail.save("thumbnail.webp")
```

`image.copy()`, `copy.copy(image)` and `copy.deepcopy(image)` do the same. The Rust
library's `FilterExt` works this way too.

The examples below assume `from zil import *`. In the lists of examples, each line is an
example of its own, on an image you have opened.

## Open images

The format is detected from the contents of the file, not its name.

```python
image = Image.open("photo.jpg")
print(image.dimensions(), image.colorspace(), image.depth(), image.format())
```

From memory:

```python
with open("photo.jpg", "rb") as file:
    image = Image.from_bytes(file.read())
```

Straight to a NumPy array, if that is all you need:

```python
pixels = zil.imread("photo.jpg")  # (height, width, 3), RGB, uint8
```

### Read only the headers

This is much faster than decoding, for example to check the size of an upload.

```python
info = zil.read_info("photo.jpg")  # or the bytes of a file
print(info.width, info.height, info.format, info.depth, info.orientation)
```

### Limits and other options

```python
options = DecoderOptions(
    max_width=10_000,  # 16384 by default
    max_height=10_000,
    strict=True,  # damaged files are errors
    jpeg_scale=JpegScale.Quarter,  # decode JPEGs at 1/4 size, faster than resizing
)
thumbnail = Image.open("photo.jpg", options)
```

| Option                    | Default | What it does                                          |
|---------------------------|---------|-------------------------------------------------------|
| `max_width`, `max_height` | 16384   | Refuse larger images                                  |
| `strict`                  | `False` | Damaged files are errors, checksums included          |
| `inflate_limit`           | 1 GiB   | The most a compressed stream may decompress to        |
| `animated`                | `True`  | Decode every frame of an animation, or only the first |
| `png_strip_to_8bit`       | `False` | Decode 16-bit PNGs to 8 bits                          |
| `png_add_alpha`           | `False` | Give PNGs without alpha an opaque one                 |
| `jpeg_colorspace`         | RGB     | `ColorSpace.Luma` decodes straight to grayscale       |
| `jpeg_scale`              | none    | Decode at 1/8 to 7/8 of the size                      |
| `jpeg_max_scans`          | 100     | The most scans a progressive JPEG may have            |

## Save images

The extension picks the format. If the format cannot store the image's depth or
colorspace, a converted copy is saved.

```python
image = Image.open("photo.jpg")

image.save("copy.png")
image.save("no-extension", ImageFormat.PNG)
image.save("copy.jpg", options=EncoderOptions(quality=90))

# into memory
png = image.to_bytes(ImageFormat.PNG)
jpeg = image.to_bytes(
    ImageFormat.JPEG,
    EncoderOptions(quality=75, jpeg_progressive=True, strip_metadata=True),
)
```

| Option                  | Default    | Used by                                 |
|-------------------------|------------|-----------------------------------------|
| `quality`               | 80         | JPEG, 1 to 100                          |
| `effort`                | 4          | GIF, TIFF, JPEG XL                      |
| `num_threads`           | 4          | TIFF, JPEG XL                           |
| `strip_metadata`        | `False`    | JPEG, PNG, WebP, TIFF                   |
| `jpeg_progressive`      | `False`    | JPEG                                    |
| `jpeg_optimize_huffman` | `False`    | JPEG: smaller files, slower             |
| `png_compression`       | `Balanced` | PNG, from `NoCompression` to `High`     |
| `gif_dither`            | `False`    | GIF, for images of more than 256 colors |
| `intensity_target`      | none       | JPEG XL: how bright white is, in nits   |

`ImageFormat.PNG.has_encoder()` and `has_decoder()` tell what a format supports; see the
[table of formats](README.md#formats).

## NumPy arrays

```python
import numpy as np

image = Image.open("photo.jpg")
array = image.to_numpy()
print(array.shape, array.dtype)  # (477, 388, 3) uint8

array[:, :, 0] //= 2  # half the red
changed = Image.from_numpy(array)
```

| Image              | Shape of the array                    |
|--------------------|---------------------------------------|
| Grayscale          | `(height, width)`                     |
| Other colorspaces  | `(height, width, channels)`           |
| Animated           | `(frames, height, width, channels)`   |

`from_numpy` takes `uint8`, `uint16`, `float32` and `float64` arrays (converted to
`float32`), of one still image. It picks grayscale, grayscale with alpha, RGB or RGBA from
the number of channels; pass a colorspace for another one, such as OpenCV's BGR. An array
that is a view with strides has to be made contiguous first:

```python
bgr = array[:, :, ::-1]
image = Image.from_numpy(np.ascontiguousarray(bgr), ColorSpace.BGR)
image.convert_colorspace(ColorSpace.RGB)
```

More than 4 channels give a `ColorSpace.MultiBand` image, for example for satellite bands.
`Image.fill` makes an image of a single value:

```python
white = Image.fill(1.0, 640, 480, ColorSpace.RGB, ImageDepth.F32)
```

## Depth and colorspace

Samples always use the full range of their type, whatever the file had.

| `ImageDepth` | NumPy type | Black to white                       |
|--------------|------------|--------------------------------------|
| `U8`         | `uint8`    | 0 to 255                             |
| `U16`        | `uint16`   | 0 to 65535                           |
| `F32`        | `float32`  | 0.0 to 1.0, and above for HDR images |

Images keep the depth of their file until you convert them:

```python
image = Image.open("photo.jpg")
image.convert_depth(ImageDepth.U16).convert_colorspace(ColorSpace.Luma)
image.save("gray.png")  # a 16-bit grayscale PNG
```

## Resize, crop and rotate

```python
image = Image.open("photo.jpg")  # 388 x 477
image.resize(100)  # 100 wide; or new_height=..., to keep the aspect ratio
assert image.dimensions() == (100, 123)

image.resize(200, 200)  # exactly that size
image.resize(150, 150, ResizeMethod.Mitchell, fit=ResizeFit.ShrinkToFit)
image.resize(50, 50, fit=ResizeFit.Percentage)
```

| `ResizeFit`    | The result                                                              |
|----------------|-------------------------------------------------------------------------|
| `Exact`        | That size, stretching the image if needed (the default)                 |
| `FitWithin`    | As large as fits in the box                                             |
| `Fill`         | As small as covers the box; crop it afterwards to get exactly that size |
| `ShrinkToFit`  | Like `FitWithin`, but never enlarges: use it for thumbnails             |
| `EnlargeToFit` | Like `FitWithin`, but never shrinks                                     |
| `Percentage`   | Percent of the current size                                             |
| `Area`         | About `new_width` pixels in total                                       |

`ResizeMethod.Lanczos3`, the default, suits most photos. `Mitchell` has less ringing,
`Bilinear` is fast, `Box` averages, and `Nearest` keeps pixel art sharp. The others are
`Lanczos2`, `Bicubic`, `CatmullRom`, `BSpline`, `Hermite` and `Sinc`.

```python
image.crop(200, 100, 50, 60)  # width, height, x, y
image.auto_orient()  # as the EXIF orientation says
image.flip(FlipDirection.Horizontal)
image.mirror(MirrorMode.West)  # the left half, reflected
image.transpose()

image.rotate(90)  # clockwise
image.rotate(12.5, background=(1.0, 0.5, 0.0))  # normalized RGB or RGBA

# a white border, 20 pixels at the sides and 10 at the top and bottom
image.pad(20, 10, fill=1.0)
# cut away a border of one color, with some tolerance
image.trim(0.05)

# transforms combine with @, the right one is applied first
image.transform(AffineTransform.scale(2, 2) @ AffineTransform.shear(0.2, 0))
```

## Filters

```python
image.gaussian_blur(3.0)  # sigma
image.box_blur(5)  # radius
image.median_filter(2)  # radius
image.bilateral(9, 50.0, 50.0)  # keeps edges
image.sharpen(1.5, threshold=0, percentage=80)

image.sobel()
image.scharr()
image.spatial(1, SpatialOperation.Maximum)  # dilate; Minimum erodes

# a 3x3, 5x5 or 7x7 kernel; results are multiplied by scale
image.convolve([[-2, -1, 0], [-1, 1, 1], [0, 1, 2]], scale=1.0)
```

The median, bilateral and spatial filters work on 8 and 16-bit images. Convert float
images first.

### Ported from ImageMagick

These give the same pixels as ImageMagick 7's options of the same name.

```python
image.level(0.1, 0.9, gamma=1.2)  # black and white points, as fractions
image.level(0.2, 0.8, inverse=True)  # +level: less contrast
image.auto_level()  # per_channel=True also removes a color cast
image.equalize()  # of the brightness, or per_channel=True

image.edge(1.0)  # radius
image.emboss(1.0, sigma=1.0)
image.despeckle()
image.bilateral_blur(7)  # window; also height, intensity_sigma, spatial_sigma

image.roll(100, -50)  # wraps around
image.splice(0, 20, 0, 0, fill=(1.0, 0.0, 0.0))  # 20 red rows on top
image.chop(0, 20, 0, 0)  # and takes 20 rows away
```

## Tone and color

```python
image.exposure(1.5)  # multiply by 1.5
image.brighten(0.1)  # add 10%, from -1.0 to 1.0
image.contrast(30.0)  # -255.0 to 255.0
image.stretch_contrast(20, 230)  # in the range of the depth
image.gamma(2.2)
image.hsl_adjust(0, 1.4, 1.0)  # hue in degrees, saturation, lightness
image.invert()

# sepia: rows are the red, green, blue and alpha that come out,
# columns those that go in and an offset
image.color_matrix([
    [0.393, 0.769, 0.189, 0, 0],
    [0.349, 0.686, 0.168, 0, 0],
    [0.272, 0.534, 0.131, 0, 0],
    [0, 0, 0, 1, 0],
])

# a math expression for every sample (0.0 to 1.0), or those of one channel
image.fx("val * 0.8")  # darker
image.fx("r: r * 1.1")  # warmer

image.transfer_curve(TransferFunction.Srgb, TransferDirection.GammaToLinear)

# a Hald color lookup table, an image such as film simulations come as
image.hald_clut(Image.open("lut.png"))

# black and white
image.convert_colorspace(ColorSpace.Luma).threshold(128, ImageThresholdType.Binary)
```

## Combine images

Images have to have the same depth and colorspace. The image a method is called on is the
one that changes; the others stay as they are.

```python
photo = Image.open("photo.jpg").convert_colorspace(ColorSpace.RGBA)
logo = Image.open("logo.png")  # RGBA

photo.composite(logo, gravity=Gravity.BottomRight)
photo.composite(logo, CompositeMethod.Multiply, x=10, y=20)
```

`CompositeMethod` has the Porter-Duff operators (`Over`, `SrcIn`, `DstOut`, `Xor`, ...) and
the blend modes (`Multiply`, `Screen`, `Overlay`, `SoftLight`, `Difference`, ...).

```python
a = Image.open("photo.jpg")
b = Image.open("other.jpg")

similarity = a.ssim(b)  # 1.0 if they are identical
averaged = zil.average([a, b])  # a new image; several exposures of one scene, less noise

a.blend(b, 0.25)  # 25% of b
a.append(b)  # side by side; or a list of images
a.smush([b], JoinDirection.Vertical, offset=10)  # with a gap
```

To combine an image with itself, pass a copy: `a.blend(a.clone(), 0.5)`.

## Change only some channels

A mask limits every operation after it, like ImageMagick's `-channel`. It belongs to the
image, and `clone()` keeps it.

```python
image = Image.open("photo.jpg")
image.set_channel_mask("RG")
image.gaussian_blur(4.0)  # blue stays sharp
image.set_channel_mask(None)
```

## Animations

GIF, APNG, WebP and JPEG XL animations open with all their frames, and operations change
each of them. GIF and PNG save them.

```python
animation = Image.open("animation.gif")
print(animation.frames_len(), animation.loop_count(), animation.frame_delays()[0])

animation.frame(0).save("first.png")  # frame() returns a new image
animation.resize(48).save("small.gif")
for number, frame in enumerate(animation.frames()):
    print(number, frame.dimensions())
```

Build one from still images of the same size, depth and colorspace:

```python
levels = [Image.fill(value, 64, 64) for value in (0, 80, 160, 240)]
animation = Image.from_frames(levels, delays=[0.5, 0.1, 0.1, 0.1], loop_count=0)
animation.save("levels.png")
```

Delays are seconds, or `(numerator, denominator)` tuples to be exact. A `loop_count` of 0
plays forever.

## Metadata and color profiles

```python
image = Image.open("photo.jpg")

for tag, value in image.exif().items():
    print(tag, value)
print(image.orientation(), image.source_bits())

with open("profile.icc", "rb") as file:
    profile = file.read()

image.set_icc_profile(profile)  # only embed a profile

# convert the pixels from the embedded profile (sRGB if there is none) and embed the new one
image.color_transform(ColorProfile.DisplayP3)
image.icc_transform(profile)
```

EXIF data and the profile are written when saving, by the formats that can. Use
`EncoderOptions(strip_metadata=True)` to leave them out.

## Handle errors

Operations raise an `Exception` that says what went wrong, and invalid arguments raise a
`ValueError`:

```python
try:
    Image.open("missing.jpg")
except Exception as error:
    print(error)
```

`zil.init_logger()` sends what the library logs to Python's `logging`.
