# Using zune-image from JavaScript and TypeScript

[Overview](README.md) · [Rust](rust.md) · [Python](python.md) · [C](c.md) · **JavaScript**

- [Install](#install)
- [Quick start](#quick-start)
- [How a pipeline runs](#how-a-pipeline-runs)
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

`zune-image` (the npm package of zune-wasm) is WebAssembly, so it runs in browsers, Web Workers, Node, Deno and Bun with
nothing native to install. Its API follows [sharp](https://sharp.pixelplumbing.com/), with
extra methods for what zune has and sharp doesn't.

## Install

```shell
npm install zune-image
```

It has TypeScript declarations, and a build for Node and Bun and one for everywhere else;
`zune-image` picks the right one. In browsers, Deno and bundlers call `await init()`
before anything else, to load the WebAssembly. In Node it is loaded already and `init()`
does nothing, so the same code runs in both. The `zune-wasm` package on npm is an old
version with another API.

To build it yourself, with [Rust](https://rustup.rs) and
[wasm-pack](https://rustwasm.github.io/wasm-pack/):

```shell
git clone https://github.com/etemesi254/zune-image
cd zune-image/crates/zune-wasm
npm run build:web      # browsers and Deno: pkg-web
npm run build:node     # Node and Bun: pkg-node
npm run build:bundler  # webpack, Vite, Rollup: pkg-bundler
```

The [zune-wasm README](../../crates/zune-wasm/README.md) covers bundlers, Deno, and builds
that use several threads.

## Quick start

In Node:

```js
const { zune } = require("zune-image");
const { readFile, writeFile } = require("node:fs/promises");

const photo = await readFile("photo.jpg");
const small = await zune(photo)
  .autoOrient()
  .resize(800, 800, { fit: "inside", withoutEnlargement: true })
  .sharpen({ sigma: 1 })
  .webp()
  .toBuffer();
await writeFile("small.webp", small);
```

In a browser, call `init()` once first:

```html
<input type="file" accept="image/*">
<img alt="The resized image">
<script type="module">
  import init, { zune } from "https://cdn.jsdelivr.net/npm/zune-image/web/zune_wasm.js";
  await init();

  document.querySelector("input").addEventListener("change", async (event) => {
    const input = new Uint8Array(await event.target.files[0].arrayBuffer());
    const output = await zune(input).resize(800).jpeg({ quality: 80 }).toBuffer();
    document.querySelector("img").src = URL.createObjectURL(new Blob([output]));
  });
</script>
```

The work happens on the thread that calls `toBuffer()`. Large images take a while, so use a
[Web Worker](../../crates/zune-wasm/examples/web/worker.js) to keep a page responsive.

There are no file names or paths: bytes go in, and bytes come out. In the examples below,
`photo`, `other`, `logo` and so on are `Uint8Array`s or Node `Buffer`s with the contents of
a file, and these are imported:

```js
const { zune, average, fromFrames } = require("zune-image");
```

## How a pipeline runs

Methods only record what to do, and nothing runs until you ask for a result, such as with
`toBuffer()`. There are two kinds:

- **sharp's methods** (`resize`, `rotate`, `blur`, `composite`, ...) each set one step of a
  fixed order, as in sharp. Calling one again replaces its settings. The
  [order](../../crates/zune-wasm/README.md#api) does not depend on the order of the calls.
- **zune's own operations** run after those, in the order you call them, as often as you
  call them: `append`, `autoLevel`, `average`, `bilateral`, `bilateralBlur`, `blend`,
  `boxBlur`, `brighten`, `channelMask`, `chop`, `colorMatrix`, `colorTransform`,
  `contrast`, `despeckle`, `edge`, `emboss`, `equalize`, `exposure`, `fx`, `haldClut`,
  `iccTransform`, `level`, `mirror`, `premultiplyAlpha`, `roll`, `scharr`, `smush`,
  `sobel`, `spatial`, `splice`, `stretchContrast`, `transferCurve`, `transpose` and
  `unpremultiplyAlpha`.

To run steps in another order, make two pipelines, and give the result of one to the other:

```js
// blur first, then resize
const blurred = await zune(photo).blur(5).png().toBuffer();
const output = await zune(blurred).resize(200).png().toBuffer();
```

`clone()` branches a pipeline, to make several outputs:

```js
const base = zune(photo).autoOrient();
const large = await base.clone().resize(300).jpeg().toBuffer();
const square = await base.clone().resize(100, 100).png().toBuffer();
```

## Open images

The format is detected from the contents.

```js
const image = zune(photo); // Uint8Array, Buffer, ArrayBuffer or another typed array
```

### Read only the headers

```js
const meta = await zune(photo).metadata();
console.log(meta.format, meta.width, meta.height, meta.channels, meta.depth, meta.orientation);
```

`stats()` does decode the image, and gives the range and mean of each channel, whether it is
opaque, and its dominant color.

### Limits and other options

```js
const thumbnail = zune(photo, {
  limitInputPixels: 10_000 * 10_000, // 16383 x 16383 by default
  failOn: "none", // decode as much as possible of damaged files
  jpegScale: 1 / 4, // decode JPEGs at 1/4 size, faster than resizing
});
```

| Option             | Default     | What it does                                                    |
|--------------------|-------------|-----------------------------------------------------------------|
| `limitInputPixels` | 268402689   | Refuse larger images, `false` for no limit                      |
| `failOn`           | `"warning"` | `"none"` or `"truncated"` decode damaged files as far as possible |
| `animated`         | `false`     | Read every frame of an animation, not only the first            |
| `page`, `pages`    | 0, 1        | The first frame to read, and how many                           |
| `autoOrient`       | `false`     | Turn the image as its EXIF orientation says                     |
| `jpegScale`        | 1           | Decode JPEGs at 1/8 to 7/8 of the size                          |

## Save images

Pick the format with a method, or `toFormat` with its name. Without one, it is the format
of the input, or PNG if that cannot be written.

```js
const png = await zune(photo).png({ compressionLevel: 9 }).toBuffer();
const jpeg = await zune(photo).jpeg({ quality: 75, progressive: true }).toBuffer();
const qoi = await zune(photo).toFormat("qoi").toBuffer();

// what was written, too
const { data, info } = await zune(photo).webp().toBuffer({ resolveWithObject: true });
console.log(info.width, info.height, info.size);

// without a promise, handy in workers
const { data: gif } = zune(photo).gif().toBufferSync();
```

| Method   | Options                                                                                 |
|----------|-----------------------------------------------------------------------------------------|
| `jpeg()` | `quality` (80), `progressive` (`false`), `optimiseCoding` (`false`): smaller files, slower |
| `png()`  | `compressionLevel`, 0 to 9 (6)                                                          |
| `gif()`  | `effort`, 1 to 10 (7), `dither` (1, 0 turns it off), `loop`, `delay`                     |
| `tiff()` | `effort`, 0 to 9 (4)                                                                    |
| `webp()` | Always lossless                                                                         |
| `jxl()`  | Always lossless; `effort`, 1 to 9 (7), `intensityTarget`: how bright white is, in nits   |
| `raw()`  | `depth`, see [below](#work-with-pixels)                                                 |
| `toFormat()` | Also `"qoi"`, `"tga"`, `"ppm"`, `"hdr"` and `"farbfeld"`                            |

Metadata is left out unless you call `keepMetadata()`. `formats()` returns what can be read
and written; see also the [table of formats](README.md#formats).

## Work with pixels

`raw()` gives the pixels, interleaved:

```js
const { data, info } = await zune(photo).raw().toBuffer({ resolveWithObject: true });
console.log(info.width, info.height, info.channels); // data.length is their product

for (let i = 0; i < data.length; i += info.channels) {
  data[i] /= 2; // half the red
}
```

Give pixels back with their size, for example to and from a canvas (4 channels):

```js
const { width, height, channels } = info;
const png = await zune(data, { raw: { width, height, channels } }).png().toBuffer();
```

A `Uint16Array` or `Float32Array` makes a 16-bit or float image, and any number of channels
works, such as satellite bands. `create` makes an image of a single color:

```js
const orange = zune({
  create: { width: 640, height: 480, channels: 3, background: "#ff8000" },
});
```

## Depth and colorspace

Processing keeps the depth of the input. Output has 8 bits unless you ask for more:

```js
const gray = await zune(photo).toColourspace("grey16").png().toBuffer(); // 16-bit grayscale

const { data } = zune(hdr).toDepth("float").raw().toBufferSync();
const samples = new Float32Array(data.buffer); // 0.0 to 1.0, and above for HDR images
```

| `toDepth`  | Typed array    | Black to white                       |
|------------|----------------|--------------------------------------|
| `"uchar"`  | `Uint8Array`   | 0 to 255                             |
| `"ushort"` | `Uint16Array`  | 0 to 65535                           |
| `"float"`  | `Float32Array` | 0.0 to 1.0, and above for HDR images |

For the alpha channel, `flatten({ background })` merges it onto a color, `removeAlpha()`
drops it, `ensureAlpha()` adds an opaque one, and `extractChannel("alpha")` makes it a
grayscale image, as it can any other channel.

`greyscale()` converts to grayscale before resizing. `toColourspace` takes `"srgb"`,
`"rgb16"`, `"b-w"`, `"grey16"` and `"cmyk"`, and for raw output also `"bgr"`, `"bgra"`,
`"argb"`, `"hsl"` and `"hsv"`. Arguments such as thresholds are from 0 to 255 whatever the
depth is.

## Resize, crop and rotate

```js
const image = zune(photo); // 388 x 477

const wide = image.clone().resize(100); // keeps the aspect ratio
const square = image.clone().resize(200, 200); // covers it, cutting off what is outside
const letterboxed = image.clone().resize(200, 200, { fit: "contain", background: "white" });
const half = image.clone().resize(50, null, { fit: "percentage" });
```

| `fit`          | The result                                                              |
|----------------|-------------------------------------------------------------------------|
| `"cover"`      | That size, cutting off what doesn't fit (the default); `position` says where |
| `"contain"`    | That size, with a `background` around the image                         |
| `"fill"`       | That size, stretching the image if needed                               |
| `"inside"`     | As large as fits in the box                                             |
| `"outside"`    | As small as covers the box                                              |
| `"percentage"` | Percent of the current size                                             |
| `"area"`       | About `width` pixels in total                                           |

`withoutEnlargement` and `withoutReduction` only ever make it smaller or larger. `kernel` is
`"lanczos3"`, which suits most photos, `"mitchell"` (less ringing), `"linear"` (fast),
`"box"` (averages), `"nearest"` (keeps pixel art sharp), `"lanczos2"`, `"cubic"`,
`"bicubic"`, `"bspline"`, `"hermite"` or `"sinc"`.

```js
const image = zune(photo);

const cropped = image.clone().extract({ left: 50, top: 60, width: 200, height: 100 });
const upright = image.clone().autoOrient(); // as the EXIF orientation says
const flopped = image.clone().flop(); // left to right; flip() is top to bottom
const mirrored = image.clone().mirror("left"); // the left half, reflected
const transposed = image.clone().transpose();

const turned = image.clone().rotate(90); // clockwise
const tilted = image.clone().rotate(12.5, { background: "#ff8000" });

const framed = image
  .clone()
  .extend({ left: 20, right: 20, top: 10, bottom: 10, background: "white" });
const trimmed = image.clone().trim({ threshold: 13 }); // cut away a border

const sheared = image.clone().affine([1, 0.2, 0, 1]); // a, b, c, d
```

## Filters

```js
const image = zune(photo);

const blurred = image.clone().blur(3); // sigma
const boxed = image.clone().boxBlur(5); // radius
const denoised = image.clone().median(5); // size
const smoothed = image.clone().bilateral(9, 50, 50); // keeps edges
const sharp = image.clone().sharpen({ sigma: 1.5, m2: 0.8 }); // m2 is the strength

const edges = image.clone().sobel(); // or scharr()
const dilated = image.clone().dilate(1); // or erode(1)
const local = image.clone().spatial(1, "gradient"); // maximum - minimum around each pixel

const embossed = image.clone().convolve({
  width: 3,
  height: 3,
  kernel: [-2, -1, 0, -1, 1, 1, 0, 1, 2], // or 5x5 or 7x7
  scale: 1, // results are divided by it
});
```

The median, bilateral and spatial filters work on 8 and 16-bit images.

### Ported from ImageMagick

These give the same pixels as ImageMagick 7's options of the same name. They are zune's
own operations, so they run in the order you call them.

```js
const leveled = image.clone().level(0.1, 0.9, 1.2); // black, white, gamma
const washed = image.clone().level(0.2, 0.8, 1, true); // +level: less contrast
const stretched = image.clone().autoLevel(); // autoLevel(true): each channel on its own
const equalized = image.clone().equalize(); // of the brightness, or equalize(true)

const edges = image.clone().edge(1); // radius
const raised = image.clone().emboss(1, 1); // radius, sigma
const clean = image.clone().despeckle();
const smooth = image.clone().bilateralBlur(7); // window; also height and the two sigmas

const rolled = image.clone().roll(100, -50); // wraps around
const banded = image.clone().splice(0, 20, 0, 0, "red"); // 20 red rows on top
const cut = image.clone().chop(0, 20, 0, 0); // and takes them away
```

## Tone and color

```js
const image = zune(photo);

const brighter = image.clone().exposure(1.5); // multiply by 1.5
const lifted = image.clone().brighten(0.1); // add 10%, from -1 to 1
const contrasty = image.clone().contrast(30); // -255 to 255
const stretched = image.clone().stretchContrast(20, 230);
const normalised = image.clone().normalise(); // find those two from the image
const vivid = image.clone().modulate({ saturation: 1.4, hue: 10 });
const tinted = image.clone().tint("orange");
const negative = image.clone().negate({ alpha: false });
const bilevel = image.clone().threshold(128);

// rows are the red, green, blue and alpha that come out,
// columns those that go in and an offset
const sepia = image.clone().colorMatrix([
  [0.393, 0.769, 0.189, 0, 0],
  [0.349, 0.686, 0.168, 0, 0],
  [0.272, 0.534, 0.131, 0, 0],
  [0, 0, 0, 1, 0],
]);

// a math expression for every sample (0 to 1), or those of one channel
const darker = image.clone().fx("val * 0.8");
const warm = image.clone().fx("r: r * 1.1");

const linear = image.clone().transferCurve("srgb", "toLinear");

// a Hald color lookup table, an image such as film simulations come as
const styled = image.clone().haldClut(lut);
```

## Combine images

The other images are converted to the depth and colorspace of the first.

```js
const marked = await zune(photo)
  .composite([
    { input: logo, gravity: "southeast" },
    { input: logo, blend: "multiply", left: 10, top: 20 },
  ])
  .jpeg()
  .toBuffer();
```

`blend` is a Porter-Duff operator (`"over"`, `"in"`, `"dest-out"`, `"xor"`, ...) or a blend
mode (`"multiply"`, `"screen"`, `"overlay"`, `"soft-light"`, `"difference"`, ...).

```js
const mixed = zune(photo).blend(other, 0.25); // 25% of other
const sideBySide = zune(photo).append([other]); // or append([other], "vertical")
const withGap = zune(photo).smush([other], "vertical", 10);
const averaged = average([photo, other]); // several exposures of one scene, to reduce noise

const similarity = await zune(photo).ssim(other); // 1 if they are identical
```

`average` starts a new pipeline, like `zune`.

## Draw

Drawings use ImageMagick's language, as in `magick -draw`. Text needs a font given to
`addFont`, as WebAssembly has no installed fonts.

```js
addFont(fontBytes); // a .ttf or .otf, as a Uint8Array or ArrayBuffer

const marked = zune(photo)
  .draw("fill none stroke red stroke-width 3 circle 100,100 100,60")
  .text("© 2026", { gravity: "southeast", left: 10, top: 10, size: 20, fill: "white" });

// an image of a drawing: of its viewbox, or of width and height
const badge = fromDrawing("viewbox 0 0 120 40 fill teal roundrectangle 0,0 119,39 8,8 " +
  "fill white font-size 18 text 14,26 'zune'");
```

`text` takes `font` (a name of an added font, or its family with `weight` and `style`),
`size`, `fill`, `stroke`, `strokeWidth`, `background`, `align`, `letterSpacing` and
`lineSpacing`. Without `gravity`, `left` and `top` are the start of the first baseline;
with it, they are measured from that side or corner.

## Change only some channels

A mask limits [zune's own operations](#how-a-pipeline-runs) called after it, like
ImageMagick's `-channel`. It does not affect sharp's methods.

```js
const image = zune(photo)
  .channelMask("RG")
  .boxBlur(4) // blue stays sharp
  .channelMask(null)
  .brighten(0.1);
```

## Animations

GIF, APNG, WebP and JPEG XL animations are read whole with `animated: true`, and operations
change each frame. GIF and PNG save them.

```js
const meta = await zune(animation).metadata();
console.log(meta.pages, meta.loop, meta.delay); // delays are in milliseconds

const small = await zune(animation, { animated: true }).resize(48).gif().toBuffer();
const third = await zune(animation, { page: 2 }).png().toBuffer();
```

Build one from still images of the same size:

```js
const level = (grey) => ({
  create: { width: 64, height: 64, channels: 3, background: { r: grey, g: grey, b: grey } },
});
const levels = await fromFrames([level(0), level(80), level(160), level(240)], {
  delay: [500, 100, 100, 100],
  loop: 0, // forever
})
  .gif()
  .toBuffer();
```

## Metadata and color profiles

```js
const meta = await zune(photo).metadata();
console.log(meta.orientation, meta.density, meta.hasProfile);
// meta.icc, meta.exif and meta.xmp are Uint8Arrays, if the image has them

const kept = await zune(photo).keepMetadata().jpeg().toBuffer();

// convert the pixels from the embedded profile (sRGB if there is none) and embed the new one
const p3 = await zune(photo).colorTransform("display-p3").png().toBuffer();
const { icc } = await zune(p3).metadata();
const custom = await zune(photo).iccTransform(icc).png().toBuffer();

// only embed a profile
const tagged = await zune(photo).withIccProfile(icc).png().toBuffer();
```

## Handle errors

Invalid arguments throw when you call the method, and problems with the image reject the
promise. Both are `Error`s that say what went wrong:

```js
try {
  await zune(new Uint8Array([1, 2, 3])).toBuffer();
} catch (error) {
  console.error(error.message);
}
```
