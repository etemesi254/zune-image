## Zune-Python: Python Bindings to zune-image

The `zil` module exposes [zune-image](https://github.com/etemesi254/zune-image) and its
image processing operations to Python.

### Features

- Decoding and encoding PNG, JPEG, GIF, TIFF, TGA, WEBP, QOI, PPM, Farbfeld, HDR and JPEG-XL,
  plus decoding of BMP, PSD, HEIC and JPEG 2000, without implicit conversions
- 8 bit, 16 bit and `float32` images, with conversion between depths and colorspaces
- Animated images (APNG, animated GIF, animated JPEG-XL): every frame is kept and processed
- Filters: blurs (gaussian, box, median, bilateral), sharpen, convolve, edge detection
  (sobel, scharr), exposure, gamma, brightness, contrast, HSL, color matrices, `fx`
  expressions, transfer curves, ICC color management, thresholding and more
- Geometry: resize (exact, fit, fill, percentage), crop, pad, trim, rotate, flip,
  mirror, transpose and affine transforms
- Multi-image operations: blend, composite, Hald CLUT, append, smush, average and SSIM
- Channel masks, like ImageMagick's `-channel`
- Decoder and encoder options, such as size limits and JPEG quality, and reading only the
  headers of an image
- Metadata: EXIF fields, ICC profiles, frame delays and loop counts
- `numpy` arrays in and out
- Type stubs (`zil.pyi`) for editors and type checkers

### Performance

- Many operations use multiple threads, e.g. sobel processes channels in parallel
- Performance-sensitive routines are written with care for the generated assembly
- The repository contains benchmarks against other libraries (opencv, vips, image-rs)

### Usage

The [Python guide](../../docs/usage/python.md) covers everything the module does. In short:

```python
import zil
from zil import Image, ImageFormat, ResizeFit

# Decode straight to numpy
pixels = zil.imread("image.png")

# Or work with the image in Rust
image = Image.open("image.png")

# Filters return a new image by default...
edges = image.sobel()
thumb = image.resize(256, 256, fit=ResizeFit.ShrinkToFit)

# ...or change the image itself with in_place=True
image.gaussian_blur(2.0, in_place=True)

# Limit operations to some channels
image.set_channel_mask("G")
image.invert(in_place=True)  # only green changes
image.set_channel_mask(None)

# Save (the format comes from the extension) or encode to bytes
image.save("out.webp")
data = image.to_bytes(ImageFormat.PNG)

# numpy round trip
array = image.to_numpy()  # (height, width, channels)
copy = Image.from_numpy(array)
```

### Building

#### Prerequisites

- `cargo/rust`: See https://www.rust-lang.org/tools/install for install instructions
- `python/pip`: See https://www.python.org/downloads/ for download and install instructions

#### Steps

1. Clone the repo

```shell
git clone https://github.com/etemesi254/zune-image
```

2. Enter the zune-python crate

```shell
cd ./zune-image/crates/zune-python
```

3. Create a virtual environment

```shell
python -m venv .env
source .env/bin/activate
```

4. Install [maturin](https://github.com/PyO3/maturin)

```shell
pip install maturin
```

5. Build with optimizations, which writes a wheel to `./target/wheels/`

```shell
maturin build --release
```

6. Install the wheel

```shell
pip install --force-reinstall ./target/wheels/zune_image-*.whl
```

Alternatively, `maturin develop --release` builds and installs into the active
virtual environment in one step.
