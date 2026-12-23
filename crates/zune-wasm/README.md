# zune-wasm

Image processing in WebAssembly with the zune image libraries, through a
chainable API modelled on [sharp](https://sharp.pixelplumbing.com/). On npm it is
[`zune-image`](https://www.npmjs.com/package/zune-image):

```sh
npm install zune-image
```

It runs wherever WebAssembly does: browsers, Web Workers, Node, Deno and Bun.
It has no native dependencies, so there are no install scripts and no
per-platform binaries.

```js
import init, { zune } from "zune-image";

await init(); // loads the WebAssembly; in Node it is already loaded and this does nothing

const input = new Uint8Array(await (await fetch("photo.jpg")).arrayBuffer());
const { data, info } = await zune(input)
  .resize(320, 240)
  .rotate(90)
  .webp()
  .toBuffer({ resolveWithObject: true });
```

The method names, their options and the way a pipeline is put together
follow sharp, so sharp's documentation and habits carry over. The work
itself is done by [zune-imageprocs](../zune-imageprocs) and the zune codecs,
so results are zune's own: close to sharp's, not identical to them.

The [JavaScript guide](../../docs/usage/javascript.md) has examples of everything it does.

The package has a build for the web and one for Node. `zune-image` picks the Node build
in Node and Bun and the web build everywhere else; `zune-image/web` and
`zune-image/node` pick one. `require("zune-image")` works in Node.

The `zune-wasm` package on npm is an old version from 2024 with another API, and is no
longer updated.

## Contents

- [Building](#building)
  - [Threads](#threads)
- [Using it](#using-it)
- [API](#api)
- [Differences from sharp](#differences-from-sharp)
- [Performance](#performance)
- [Examples](#examples)
- [Tests](#tests)

## Building

To use it, `npm install zune-image` is enough. To build it yourself, use
[wasm-pack](https://rustwasm.github.io/wasm-pack/), choosing the target for where the
package will run:

```sh
cd crates/zune-wasm

wasm-pack build --release --target web     --out-dir pkg-web     # browsers, Deno, plain ES modules
wasm-pack build --release --target bundler --out-dir pkg-bundler # webpack, Vite, Rollup
wasm-pack build --release --target nodejs  --out-dir pkg-node    # Node, Bun (CommonJS)
```

Each output directory is an npm package: `zune_wasm.js`, the `.wasm` file and
TypeScript declarations.

WebAssembly SIMD makes most operations 10-20% faster and is supported by
every current browser, Node and Deno:

```sh
RUSTFLAGS="-C target-feature=+simd128" wasm-pack build --release --target web
```

Without wasm-pack, build the crate and run `wasm-bindgen` yourself. The
`wasm-bindgen` CLI version must match the crate's (`cargo tree -p zune-wasm -i wasm-bindgen`):

```sh
cargo build -p zune-wasm --target wasm32-unknown-unknown --release
wasm-bindgen --target web --out-dir pkg-web target/wasm32-unknown-unknown/release/zune_wasm.wasm
```

The `.wasm` file is about 5.5 MB: about 1 MB compressed with Brotli, 1.5 MB
with gzip.

### Threads

With the `threads` feature, image operations (resizing, blurring,
sharpening, rotating and most others) run on a pool of Web Workers, through
[wasm-bindgen-rayon](https://github.com/RReverser/wasm-bindgen-rayon) and the
same rayon thread pool zune uses natively. Decoding and encoding mostly stay
on one thread (JPEG XL decoding uses the pool too). The output is identical to
the single-threaded build's.

Building it needs a nightly toolchain, to rebuild the standard library with
WebAssembly atomics and shared memory, and the `web` target:

```sh
npm run build:web-threads      # pages that import the package directly: pkg-web-threads
npm run build:bundler-threads  # webpack, Vite, Parcel: pkg-bundler-threads
```

Each runs `rustup run nightly wasm-pack build --target web` with
`--features threads-no-bundler` (or `threads`), `-Z build-std=panic_abort,std`,
and `RUSTFLAGS` with `+atomics,+bulk-memory` and the linker flags for shared
memory (`--shared-memory`, `--import-memory`, `--max-memory` and the TLS
exports); see `package.json` for the full command. Rust no longer turns on
shared memory with `+atomics` by itself, so the linker flags are needed.

Using it:

- Pages must be cross-origin isolated to share memory between workers: serve
  them with `Cross-Origin-Opener-Policy: same-origin` and
  `Cross-Origin-Embedder-Policy: require-corp`. `self.crossOriginIsolated`
  tells whether a page is.
- Start the pool once, after `init()`:

  ```js
  import init, { initThreadPool, zune, concurrency } from "./pkg-web-threads/zune_wasm.js";

  await init();
  await initThreadPool(navigator.hardwareConcurrency);
  concurrency(); // the number of threads, as in sharp
  ```

- Call zune from a Web Worker, as the [web example](examples/web) does. It
  works on the main thread too, but waiting threads spin there, and the
  page cannot respond until a pipeline finishes.
- Node is not supported: build the `nodejs` target without `threads`.
- Ship the single-threaded build as well, for browsers or pages without
  cross-origin isolation, and pick one at run time: the web example falls back
  to `pkg-web` when `pkg-web-threads` is missing or the page is not isolated.

## Using it

### Browser

A page without a bundler can load the package from a CDN, or the `web/` folder of
`node_modules/zune-image` served with the page:

```html
<script type="module">
  import init, { zune } from "https://cdn.jsdelivr.net/npm/zune-image/web/zune_wasm.js";

  await init(); // fetches zune_wasm_bg.wasm next to the script

  const file = document.querySelector("input[type=file]").files[0];
  const input = new Uint8Array(await file.arrayBuffer());

  const output = await zune(input).resize(800).jpeg({ quality: 80 }).toBuffer();
  document.querySelector("img").src = URL.createObjectURL(new Blob([output], { type: "image/jpeg" }));
</script>
```

Large images take a while, so in a page, run the work in a
[Web Worker](examples/web/worker.js) to keep the page responsive. Inside a
worker, `toBufferSync()` returns `{ data, info }` straight away.

### Node and Bun

```js
const { zune } = require("zune-image"); // or: import { zune } from "zune-image";
const { readFile, writeFile } = require("node:fs/promises");

const input = await readFile("photo.jpg"); // a Buffer is a Uint8Array
await writeFile("thumb.png", await zune(input).resize(200, 200).png().toBuffer());
```

There are no file paths: pass the file's bytes in, and write the bytes that
come out.

### Deno

```js
import init, { zune } from "./pkg-web/zune_wasm.js";

await init({ module_or_path: await Deno.readFile("./pkg-web/zune_wasm_bg.wasm") });
const output = await zune(await Deno.readFile("photo.jpg")).greyscale().png().toBuffer();
```

### Bundlers

The npm package gives bundlers the web build. Call `init()`: webpack 5, Vite, Rollup and
esbuild find the `.wasm` file through `new URL(..., import.meta.url)`.

```js
import init, { zune } from "zune-image";

await init();
```

With a build of your own for the `bundler` target, import it and the bundler loads the
WebAssembly; Vite needs [`vite-plugin-wasm`](https://github.com/Menci/vite-plugin-wasm).

## API

`zune(input?, options?)` and `new Zune(input?, options?)` create a pipeline.
Methods record what to do and return the pipeline, so they chain. Nothing
runs until `toBuffer()`, `metadata()` or `stats()` is called.

```ts
zune(input: Uint8Array | ArrayBuffer | ArrayBufferView, options?: ZuneOptions): Zune
zune(options: { create: CreateOptions }): Zune
```

As in sharp, each method sets one step of a fixed pipeline, and calling a
method again replaces its earlier settings. So the order steps run in does
not depend on the order of the calls: `extend(10).resize(100)` resizes, then
extends. The order is:

1. auto-orientation;
2. the rotation and flips, if `rotate` came before `resize`, `extract` or `trim`;
3. trim, then an extract given before `resize`;
4. flatten, gamma, greyscale;
5. resize;
6. otherwise, the rotation and flips;
7. the crop or embed of `cover` and `contain`;
8. an extract given after `resize`;
9. affine, extend, median, threshold, dilate, erode, blur, convolve, recomb, modulate, sharpen;
10. composite;
11. linear, normalise, tint, removeAlpha, ensureAlpha;
12. [zune's own operations](#zunes-own-operations), in the order they were called;
13. output colourspace and depth, and extractChannel;
14. negate.

The TypeScript declarations (`zune_wasm.d.ts`) type every method and option.

### Constructor options

| Option | Supported |
|---|---|
| `raw: { width, height, channels, pageHeight }` | yes, also with `depth` (taken from `Uint16Array` and `Float32Array` inputs) and more than 4 channels |
| `create: { width, height, channels, background, pageHeight }` | yes; `noise` is not |
| `animated`, `pages`, `page` | yes |
| `autoOrient` | yes |
| `failOn` | `none` and `truncated` decode leniently; `warning` and `error` strictly |
| `limitInputPixels` | yes, default 268402689 |
| `jpegScale` | not in sharp: decode JPEGs at 1/8 to 7/8 of their size |

### Methods

Each row names the zune-imageprocs operation behind the method.

| Method | Done by | Notes |
|---|---|---|
| `metadata()` | the decoders' headers | format, size, dimensions, space, channels, depth, density, chroma subsampling, progressive, palette, bits per sample, alpha, orientation, pages, delay, loop, background, `icc`, `exif`, `xmp` |
| `stats()` | | per-channel min, max, mean, stdev; opacity, entropy, sharpness, dominant color |
| `clone()` | | |
| `resize(width, height, options)` | `Resize`, `Crop`, `Pad` | `fit`, `position`, `background`, `kernel`, `withoutEnlargement`, `withoutReduction`. Not in sharp: the fits `percentage` and `area`, and the kernels `box`, `bicubic`, `hermite`, `bspline` and `sinc`. `entropy` and `attention` crop from the centre |
| `extend(...)` | `Pad` | `background` and `copy` |
| `extract(region)` | `Crop` | |
| `trim(options)` | `Trim`, `Crop` | `threshold` and `margin`, against the top-left pixel |
| `rotate`, `autoOrient`, `flip`, `flop` | `Rotate`, `AutoOrient`, `Flip` | |
| `affine(matrix, options)` | `AffineTransform` | `odx`, `ody`; the uncovered area is black or transparent |
| `sharpen(options)` | `Sharpen` | `sigma`, `m2` (strength), `x1` (threshold) |
| `median(size)` | `MedianBlur` | |
| `blur(sigma)` | `Blur`; `Convolve` for the 3x3 box blur without arguments | |
| `dilate(width)`, `erode(width)` | `SpatialOps` maximum, minimum | |
| `flatten(options)` | `Composite` | |
| `gamma(gamma, gammaOut)` | `Gamma` | by `gamma / gammaOut` |
| `negate(options)` | `Invert`; `ColorMatrix` with alpha | |
| `normalise(options)` / `normalize` | `StretchContrast` | between the `lower` and `upper` luminance percentiles |
| `convolve(kernel)` | `Convolve` | square 3x3, 5x5 or 7x7 |
| `threshold(value, options)` | `Threshold` | greyscale first unless `greyscale: false`. Not in sharp: `method`, one of `binary`, `binaryInverse`, `truncate`, `toZero` |
| `linear(a, b)`, `recomb(matrix)` | `ColorMatrix` | |
| `modulate(options)` | `HsvAdjust`, `Brighten` | `brightness`, `saturation`, `hue`, `lightness` |
| `tint(color)` | `ColorMatrix` | |
| `greyscale()` / `grayscale`, `toColourspace` / `toColorspace` | colorspace conversion | `srgb`, `rgb16`, `b-w`, `grey16`, `cmyk`, and for raw output `bgr`, `bgra`, `argb`, `hsl`, `hsv` |
| `removeAlpha`, `ensureAlpha`, `extractChannel` | colorspace conversion, `ColorMatrix` | |
| `composite(images)` | `Composite` | all of sharp's `blend` modes, `gravity`, `top`/`left`, `tile`; `create` and `raw` inputs |
| `toBuffer(options)` | the zune encoders | resolves with bytes, or `{ data, info }` with `resolveWithObject` |
| `toUint8Array()`, `toBufferSync()` | | `{ data, info }`; `toBufferSync` without a promise |
| `toFormat`, `jpeg`, `png`, `webp`, `gif`, `tiff`, `jxl`, `raw` | the zune encoders | see [formats](#formats) |
| `keepMetadata`, `withMetadata`, `keepExif`, `keepIccProfile` | | metadata is stripped unless kept |
| `toDepth(depth)` | | not in sharp: output with `uchar`, `ushort` or `float` samples |
| `withIccProfile(bytes)` | | embeds a profile without converting pixels |
| `ssim(image)` | `ssim` | not in sharp: resolves with how similar the result is to another image, 1 if identical |
| `formats()`, `versions()` | | what the build reads and writes |
| `concurrency()` | | the number of threads operations run on: 1, or the pool size with [threads](#threads) |
| `initThreadPool(threads)` | | starts the thread pool, in [threads](#threads) builds only |

### Zune's own operations

Operations sharp has no method for. They run in the order they are called, after the
steps that follow sharp, and can be called more than once.

| Method | Done by | Notes |
|---|---|---|
| `exposure(exposure, blackPoint)`, `brighten(amount)`, `contrast(amount)`, `stretchContrast(lower, upper)` | the same | |
| `colorMatrix(matrix)`, `fx(expression)` | the same | on samples from 0 to 1 |
| `transferCurve(function, direction)` | `TransferCurve` | `toLinear` or `toGamma` |
| `colorTransform(profile)`, `iccTransform(bytes)` | the same | also keep the metadata, for the profile |
| `haldClut(image)` | `HaldClut` | |
| `level(black, white, gamma, inverse)`, `autoLevel(perChannel)`, `equalize(perChannel)` | `Level`, `AutoLevel`, `Equalize` | black and white from 0 to 1; ImageMagick's `-level`, `+level`, `-auto-level` and `-equalize` |
| `bilateral(diameter, sigmaColor, sigmaSpace)`, `boxBlur(radius)`, `sobel()`, `scharr()` | the same | |
| `edge(radius)`, `emboss(radius, sigma)`, `despeckle()` | the same | ImageMagick's `-edge`, `-emboss` and `-despeckle` |
| `bilateralBlur(width, height, intensitySigma, spatialSigma)` | `BilateralBlur` | ImageMagick's `-bilateral-blur`; compares the brightness of whole pixels |
| `spatial(radius, operation)` | `SpatialOps` | `contrast`, `maximum`, `gradient`, `minimum`, `mean` |
| `mirror(keep)`, `transpose()` | the same | |
| `roll(x, y)`, `splice(width, height, left, top, background)`, `chop(width, height, left, top)` | the same | ImageMagick's `-roll`, `-splice` and `-chop`; splice is white by default |
| `premultiplyAlpha()`, `unpremultiplyAlpha()` | `PremultiplyAlpha` | |
| `blend(image, alpha)`, `append(images, direction)`, `smush(images, direction, offset)` | the same | the images are converted to match |
| `channelMask(channels)` | | limits the operations of this table called after it |
| `draw(mvg)` | `Mvg` | shapes, paths and text in ImageMagick's drawing language, as in `magick -draw`; the `image` primitive is not supported |
| `text(text, { left, top, gravity, align, font, weight, style, size, fill, stroke, strokeWidth, background, letterSpacing, lineSpacing })` | `DrawText` | lines split at `\n`; without `gravity`, `top` is the baseline |

`average(images)` and `fromFrames(images, { delay, loop })` create a pipeline from
several images, and `fromDrawing(mvg, { width, height, background, scale })` one from a
drawing, of the size given or of its `viewbox`.

#### Fonts

WebAssembly has no font files or installed fonts, so text, in `text()` or in a drawing,
uses the fonts given to `addFont(bytes)`. It returns the font's names; `fonts()` lists the
fonts added and `clearFonts()` removes them. They are kept for every pipeline.

```js
addFont(await (await fetch("/fonts/Inter-Regular.ttf")).arrayBuffer());
addFont(await (await fetch("/fonts/Inter-Bold.ttf")).arrayBuffer());

const card = await zune(photo)
  .text("Hello", { gravity: "southeast", left: 12, top: 12, size: 32, fill: "white" })
  .text("small print", { font: "Inter", weight: "bold", left: 12, top: 20, size: 12 })
  .draw("fill none stroke white stroke-width 4 roundrectangle 8,8 200,100 12,12")
  .png()
  .toBuffer();
```

`font` is a font's full name (`"Inter Bold"`), PostScript name (`"Inter-Bold"`) or family
(`"Inter"`, its regular font). With `weight` or `style` it is the family to pick from.
Without `font`, text uses the added font closest to a regular one. The same names work for
`font` and `font-family` in drawings.

Drawing adds tiny-skia and ttf-parser to the module; build with
`--no-default-features --features console_error_panic_hook` to leave it out.

Methods that zune has no operation for throw an error that says so:
`unflatten`, `clahe`, `boolean`, `bandbool`, `joinChannel`, `avif`, `heif`,
`toFile`.

### Formats

| Format                           | Read          | Write         | Write options                                               |
|----------------------------------|---------------|---------------|-------------------------------------------------------------|
| JPEG                             | ✅             | ✅             | `quality` (80), `progressive`, `optimiseCoding`             |
| PNG, APNG                        | ✅             | ✅, animated   | `compressionLevel` (6)                                      |
| GIF                              | ✅             | ✅, animated   | `effort` (7), `dither` (1, 0 turns it off), `loop`, `delay` |
| TIFF                             | ✅, first page | ✅, lossless   | `effort` (4)                                                |
| WebP                             | ✅             | lossless only | `effort`                                                    |
| JPEG XL                          | ✅             | lossless only | `effort`, `intensityTarget`                                 |
| HEIF/HEIC, JPEG 2000, BMP, PSD   | ✅             | ✗             |                                                             |
| QOI, PPM, Farbfeld, HDR, TGA     | ✅             | ✅             |                                                             |
| raw pixels                       | ✅             | ✅             | `depth`: `uchar`, `ushort`, `float`                         |

When no format is chosen, the output format is the input's if zune can write
it, raw for raw input, and PNG otherwise. Output is 8-bit unless
`toColourspace("rgb16")` or `toColourspace("grey16")` asks for 16-bit, or `toDepth`
for any other depth.

## Differences from sharp

The API follows sharp; the image processing is zune's. That means:

- **Results differ in detail.** Resampling, blurs, sharpening, colour
  conversion and the rest are zune-imageprocs' algorithms, so pixels are close
  to sharp's but not the same.
- **Input and output are bytes.** There are no file paths, streams or
  callbacks. Inputs are `Uint8Array`, `ArrayBuffer` or any typed array (a
  Node `Buffer` works), and `toBuffer()` resolves with a `Uint8Array`.
  `metadata()` returns `icc`, `exif` and `xmp` as `Uint8Array`s.
- **Greyscale has one channel.** `greyscale()` produces a grey image (with
  alpha if there was some); use `toColourspace("srgb")` for three channels.
- **Animation.** GIF and PNG output keep every frame (PNG as APNG). Other
  formats get the first frame.
- **What the operations offer:**
  - `extend` has `background` and `copy`;
  - `convolve` takes square 3, 5 or 7 kernels without an offset;
  - `affine` fills with black or transparency and has no `idx`/`idy` or interpolator choice;
  - `trim` compares with the top-left pixel.

  Other values throw an error.
- **Not available:** `unflatten`, `clahe`, `boolean`, `bandbool`,
  `joinChannel`, smart crops, AVIF/HEIF output, `create.noise` and text
  input. ICC profiles are only applied by `colorTransform` and `iccTransform`.
- **Threads:** `concurrency()` reports the thread count but cannot change it:
  the pool size is set once, by `initThreadPool` in a [threads](#threads)
  build. Builds without threads run on one thread.

## Performance

These timings come from a 7680 x 4320 progressive JPEG on one core, in Node
22, with a build without SIMD. The figures are milliseconds per run.

| Pipeline | sharp (native) | zune-wasm |
|---|---|---|
| decode, encode JPEG | 857 | 1392 |
| `resize(800)`, JPEG | 329 | 1277 |
| `resize(200)`, WebP | 372 | 1363 |
| `resize(1000).rotate(90)`, PNG | 389 | 1415 |
| `resize(1000).blur(3)`, JPEG | 435 | 1311 |
| `resize(1000).greyscale().normalise()`, JPEG | 500 | 1229 |

Native libvips, with threads and shrink-on-load decoding, is 1.6-4x faster on
images this large; a [threads](#threads) build narrows the gap. At web sizes the times are short: a 1200 x 800 JPEG takes
29 ms for `resize(400).webp()` and 50 ms for `resize(800).jpeg()`; a
1920 x 1080 one 83 and 94 ms.

With threads, in Chrome on a two-core machine, in a Web Worker, with SIMD.
Milliseconds per run on a 7680 x 4320 and a 2500 x 1786 JPEG:

| Pipeline | 7680 x 4320, 1 thread | 2 threads | 2500 x 1786, 1 thread | 2 threads |
|---|---|---|---|---|
| decode, encode JPEG | 679 | 641 | 121 | 122 |
| `resize(800)`, JPEG | 691 | 489 | 146 | 124 |
| `resize(1000).blur(3)`, JPEG | 903 | 571 | 186 | 153 |
| `blur(5)`, raw | 1308 | 974 | 202 | 141 |
| `rotate(33)`, raw | 1900 | 1626 | 250 | 207 |
| `sharpen()`, raw | 1668 | 1021 | 278 | 164 |
| `resize(4000)`, raw | 1094 | 755 | 472 | 310 |

The operations themselves run up to 1.7 times faster on two cores; decoding
and encoding, which are single-threaded, set the floor. More cores help the
operations further.

## Examples

- [`examples/web`](examples/web): a page that edits images in the browser.
  It runs the pipeline in a Web Worker and shows the chain behind each
  result. Build the `web` target (and `web-threads` for threads), run
  `npm run example:web`, then open http://localhost:8080/examples/web/.
  [`serve.py`](examples/web/serve.py) serves the crate directory
  cross-origin isolated, so the worker can use the threaded build; any other
  static server works with the single-threaded one.
- [`examples/node/thumbnails.mjs`](examples/node/thumbnails.mjs): thumbnails
  from the command line. Build the `nodejs` target, then run
  `node examples/node/thumbnails.mjs photo.jpg`.

## Tests

```sh
npm run build:node      # or: wasm-pack build --release --target nodejs --out-dir pkg-node
npm test                # node --test tests/node/*.test.mjs
cargo test -p zune-wasm # the Rust parts
```

`ZUNE_WASM_PKG` points the tests at another build.
