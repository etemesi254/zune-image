## Zune-TIFF

A fast TIFF and BigTIFF decoder and encoder.

Part of the [zune-image](https://github.com/etemesi254/zune-image) family, and the TIFF backend of
`zune-image`.

### Features

- Decodes strips and tiles, whole pixels and planes, any number of pages, both byte orders and
  BigTIFF.
- Compressions: none, LZW, Deflate, PackBits, CCITT RLE, Group 3 and Group 4 fax, and JPEG.
- Samples of 1 to 64 bits, signed, unsigned and float, also when a pixel has samples of different
  sizes.
- Gray, RGB, palette, CMYK, YCbCr with subsampling, L\*a\*b\* and multi-band images, with alpha.
- Two ways to decode: as an image that uses the full range of `u8`, `u16` or `f32`, or as the
  numbers the file has, for elevations and other data.
- Decodes to whole pixels or to a buffer for each component.
- Decodes a part of an image, reading only the strips or tiles that are needed.
- Decodes a few rows at a time, also from an image that is one large Deflate or uncompressed strip.
- Reads every tag, including EXIF, GPS and GeoTIFF ones.
- Accepts files with missing or wrong tags like libtiff does; strict mode reports them instead.
- Encodes 8 to 64 bit samples with Deflate, LZW, PackBits or no compression, as TIFF or BigTIFF.
- Uses several threads, `no_std` with `alloc`, no unsafe code.

Zstd, WebP, LERC, LogLuv and ThunderScan are not supported. Their compressed data can be read with
`TiffDecoder::read_raw_chunk`.

### Decoding

```rust
use zune_core::bytestream::ZCursor;
use zune_tiff::TiffDecoder;

let data = std::fs::read("scan.tiff").unwrap();
let mut decoder = TiffDecoder::new(ZCursor::new(&data));
decoder.decode_headers().unwrap();

for page in 0..decoder.num_pages() {
    decoder.select_page(page).unwrap();
    // U8, U16 or F32, with the components of decoder.colorspace()
    let pixels = decoder.decode().unwrap();
}
```

Numbers that are not an image, as they are stored:

```rust
use zune_tiff::{tags, TiffSamples};

if let TiffSamples::I16(elevations) = decoder.decode_samples().unwrap() {
    let scale = decoder.tag(tags::GEO_PIXEL_SCALE).unwrap();
}
```

### Encoding

```rust
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;
use zune_tiff::{Compression, TiffEncoder};

let (width, height) = (32, 16);
let pixels = vec![100_u8; width * height * 3];
let options = EncoderOptions::new(width, height, ColorSpace::RGB, BitDepth::Eight);

let mut encoder = TiffEncoder::new(&pixels, options);
encoder.set_compression(Compression::Lzw);
let mut tiff = Vec::new();
encoder.encode(&mut tiff).unwrap();
```

### Through zune-image

With the `tiff` feature (on by default), `Image::open("a.tiff")` reads the first page that is a whole
image, with its ICC profile and EXIF fields, and `image.save("a.tiff")` writes one.
JPEG compressed files also need its `jpeg` feature.

### Crate features

| feature | on  | what it does                                                   |
|---------|-----|----------------------------------------------------------------|
| `std`   | yes | Decode and encode on several threads, `std::error::Error`      |
| `jpeg`  | yes | Decode JPEG compressed files with `zune-jpeg`                  |
| `log`   | no  | Log details and problems of a file                             |
