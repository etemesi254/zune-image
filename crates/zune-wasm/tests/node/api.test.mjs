// Behaviour of zune-wasm's API, run with Node's test runner against a
// build for Node:
//
//   wasm-pack build --target nodejs --out-dir pkg-node
//   node --test tests/node/*.test.mjs
//
// ZUNE_WASM_PKG points at another build directory.

import { test, describe } from "node:test";
import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { existsSync, readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import path from "node:path";

const here = path.dirname(fileURLToPath(import.meta.url));
const pkg = process.env.ZUNE_WASM_PKG ?? path.join(here, "../../pkg-node");
const require = createRequire(import.meta.url);
const { zune, Zune, formats, versions, concurrency, fromDrawing, addFont, fonts, clearFonts } = require(
  path.resolve(pkg, "zune_wasm.js"),
);

const images = path.join(here, "../../../../test-images");
const read = (name) => readFileSync(path.join(images, name));
const jpeg = read("jpeg/2029.jpg"); // 388 x 477, RGB, EXIF and XMP
const png16 = read("png/msn_photo.png"); // 22 x 19, 16-bit with alpha
const gif = read("gif/anim_tiny_64x64_120f.gif"); // 120 frames, opaque
const stillGif = read("gif/transparent_still_120x80.gif");

const info = async (pipeline) => (await pipeline.toBuffer({ resolveWithObject: true })).info;
const raw = async (pipeline) => pipeline.raw().toBuffer({ resolveWithObject: true });
const solid = (width, height, background, channels = 3) =>
  zune({ create: { width, height, channels, background } });

describe("input", () => {
  test("accepts Uint8Array, Buffer, ArrayBuffer and other typed arrays", async () => {
    const u8 = new Uint8Array(jpeg);
    for (const input of [jpeg, u8, u8.buffer.slice(u8.byteOffset, u8.byteOffset + u8.byteLength), new DataView(u8.buffer, u8.byteOffset, u8.byteLength)]) {
      const meta = await zune(input).metadata();
      assert.equal(meta.width, 388);
    }
  });

  test("new Zune and zune() are the same", async () => {
    assert.equal((await new Zune(jpeg).metadata()).format, "jpeg");
  });

  test("creates an image from options alone", async () => {
    const { data, info: i } = await raw(solid(4, 2, "#ff8000"));
    assert.deepEqual([i.width, i.height, i.channels], [4, 2, 3]);
    assert.deepEqual([...data.slice(0, 3)], [255, 128, 0]);
  });

  test("reads raw pixels", async () => {
    const pixels = new Uint8Array([255, 0, 0, 0, 255, 0]);
    const { data } = await raw(zune(pixels, { raw: { width: 2, height: 1, channels: 3 } }));
    assert.deepEqual([...data], [...pixels]);
  });

  test("rejects file paths and unknown data", async () => {
    assert.throws(() => zune("photo.jpg"), /File paths are not supported/);
    await assert.rejects(zune(new Uint8Array([1, 2, 3])).toBuffer(), /unsupported image format/);
  });

  test("respects limitInputPixels", async () => {
    await assert.rejects(zune(jpeg, { limitInputPixels: 100 }).toBuffer(), /pixel limit/);
  });
});

describe("metadata and stats", () => {
  test("JPEG header facts", async () => {
    const m = await zune(jpeg).metadata();
    assert.equal(m.format, "jpeg");
    assert.equal(m.space, "srgb");
    assert.equal(m.channels, 3);
    assert.equal(m.chromaSubsampling, "4:2:0");
    assert.equal(m.isProgressive, false);
    assert.equal(m.density, 72);
    assert.ok(m.exif instanceof Uint8Array && m.exif.length > 6);
    assert.match(m.xmpAsString, /x:xmpmeta/);
  });

  test("16-bit PNG", async () => {
    const m = await zune(png16).metadata();
    assert.equal(m.depth, "ushort");
    assert.equal(m.bitsPerSample, 16);
    assert.deepEqual(m.background, { r: 255, g: 255, b: 255 });
  });

  test("animated GIF: pages, delays, loop; alpha only if used", async () => {
    const m = await zune(gif).metadata();
    assert.equal(m.pages, 120);
    assert.equal(m.delay.length, 120);
    assert.equal(m.loop, 4);
    assert.equal(m.channels, 3);
    assert.equal(m.hasAlpha, false);
  });

  test("a still GIF is one page that plays once", async () => {
    const m = await zune(stillGif).metadata();
    assert.deepEqual([m.pages, m.loop, m.delay], [1, 1, [0]]);
  });

  test("stats", async () => {
    const s = await zune(jpeg).stats();
    assert.equal(s.channels.length, 3);
    assert.equal(s.isOpaque, true);
    assert.ok(s.entropy > 6 && s.entropy < 8);
    assert.ok(s.sharpness > 0);
  });
});

describe("resize", () => {
  const cases = [
    [{ width: 200 }, [200, 246]],
    [{ height: 100 }, [81, 100]],
    [{ width: 150, height: 150 }, [150, 150]],
    [{ width: 150, height: 150, fit: "contain" }, [150, 150]],
    [{ width: 150, height: 150, fit: "fill" }, [150, 150]],
    [{ width: 150, height: 150, fit: "inside" }, [122, 150]],
    [{ width: 150, height: 150, fit: "outside" }, [150, 184]],
    [{ width: 800, withoutEnlargement: true }, [388, 477]],
  ];
  for (const [options, size] of cases) {
    test(JSON.stringify(options), async () => {
      const i = await info(zune(jpeg).resize(options));
      assert.deepEqual([i.width, i.height], size);
    });
  }

  test("width and height arguments; every resize runs", async () => {
    const i = await info(zune(jpeg).resize(10, 10).resize(64, 32));
    assert.deepEqual([i.width, i.height], [64, 32]);
  });

  test("contain pads with the background", async () => {
    const { data, info: i } = await raw(solid(10, 20, "red").resize(20, 20, { fit: "contain", background: "blue" }));
    assert.deepEqual([...data.slice(0, 3)], [0, 0, 255]);
    assert.deepEqual([...data.slice((10 * i.width + 10) * 3, (10 * i.width + 10) * 3 + 3)], [255, 0, 0]);
  });
});

describe("operations run in the order they are called", () => {
  test("a rotation after a resize turns the resized image", async () => {
    const i = await info(zune(jpeg).resize(200, 100).rotate(90));
    assert.deepEqual([i.width, i.height], [100, 200]);
  });

  test("extract before resize crops the input, after it the output", async () => {
    const pre = await info(zune(jpeg).extract({ left: 0, top: 0, width: 300, height: 200 }).resize(150));
    const post = await info(zune(jpeg).resize(150).extract({ left: 0, top: 0, width: 100, height: 50 }));
    assert.deepEqual([pre.width, pre.height, post.width, post.height], [150, 100, 100, 50]);
  });

  test("extend before resize pads the input, after it the output", async () => {
    const before = await info(zune(jpeg).extend(10).resize(100));
    const after = await info(zune(jpeg).resize(100).extend(10));
    assert.deepEqual([before.width, after.width, after.height], [100, 120, 143]);
  });

  test("flip then rotate is the same as rotate then flop", async () => {
    const a = await zune(jpeg).flip().rotate(90).raw().toBuffer();
    const b = await zune(jpeg).rotate(90).flop().raw().toBuffer();
    const c = await zune(jpeg).rotate(90).flip().raw().toBuffer();
    assert.deepEqual(a, b);
    assert.notDeepEqual(a, c);
  });

  test("every call runs, so extending twice adds both", async () => {
    const twice = await info(zune(jpeg).extend(5).extend(5));
    assert.deepEqual([twice.width, twice.height], [408, 497]);
  });
});

describe("geometry", () => {
  test("rotate by any angle grows the canvas", async () => {
    const i = await info(zune(jpeg).extract({ left: 0, top: 0, width: 100, height: 50 }).rotate(30));
    assert.ok(i.width >= 111 && i.width <= 113 && i.height >= 93 && i.height <= 95, `${i.width}x${i.height}`);
  });

  test("extend with a background or a copy of the edge", async () => {
    for (const extendWith of ["background", "copy"]) {
      const i = await info(zune(jpeg).extend({ top: 1, bottom: 2, left: 3, right: 4, extendWith }));
      assert.deepEqual([i.width, i.height], [395, 480]);
    }
    assert.throws(() => zune(jpeg).extend({ top: 1, extendWith: "mirror" }), /not supported/);
  });

  test("trim reports the offsets", async () => {
    const framed = await solid(20, 10, "white").extend({ top: 5, left: 7, background: "black" }).png().toBuffer();
    const i = await info(zune(framed).trim());
    assert.deepEqual([i.width, i.height, i.trimOffsetLeft, i.trimOffsetTop], [20, 10, -7, -5]);
  });

  test("affine", async () => {
    const i = await info(zune(jpeg).affine([1, 0.3, 0, 1]));
    assert.ok(i.width > 388, `${i.width}x${i.height}`);
  });
});

describe("colour and channels", () => {
  test("greyscale has one channel", async () => {
    assert.equal((await info(zune(jpeg).greyscale().png())).channels, 1);
    assert.equal((await raw(zune(jpeg).greyscale())).info.channels, 1);
    assert.equal((await info(zune(png16).greyscale().png())).channels, 2);
  });

  test("output is 8-bit sRGB unless toColourspace says otherwise", async () => {
    assert.equal((await zune(await zune(png16).png().toBuffer()).metadata()).depth, "uchar");
    assert.equal((await zune(await zune(png16).toColourspace("rgb16").png().toBuffer()).metadata()).depth, "ushort");
    assert.equal((await info(zune(jpeg).toColourspace("b-w").png())).channels, 1);
    assert.equal((await info(zune(jpeg).greyscale().toColourspace("srgb").png())).channels, 3);
  });

  test("alpha", async () => {
    assert.equal((await info(zune(jpeg).ensureAlpha().png())).channels, 4);
    assert.equal((await info(zune(png16).removeAlpha().png())).channels, 3);
    assert.equal((await info(zune(jpeg).extractChannel("green").png())).channels, 1);
  });

  test("threshold, negate, linear, modulate, tint, normalise run", async () => {
    for (const build of [
      (s) => s.threshold(100), (s) => s.negate(), (s) => s.linear(1.2, -10),
      (s) => s.modulate({ brightness: 1.1, saturation: 0.5, hue: 30 }), (s) => s.tint("#ff8800"),
      (s) => s.normalise(), (s) => s.recomb([[0.4, 0.8, 0.2], [0.3, 0.7, 0.2], [0.3, 0.5, 0.1]]),
      (s) => s.gamma(), (s) => s.blur(2), (s) => s.sharpen({ sigma: 1 }), (s) => s.median(3),
      (s) => s.convolve({ width: 3, height: 3, kernel: [-1, 0, 1, -2, 0, 2, -1, 0, 1] }),
    ]) {
      const i = await info(build(zune(jpeg)));
      assert.deepEqual([i.width, i.height], [388, 477]);
    }
  });
});

describe("zune operations", () => {
  test("filters keep the size", async () => {
    const pipelines = [
      zune(jpeg).level(0.1, 0.9, 1.2),
      zune(jpeg).level(0.1, 0.9, 1, true),
      zune(jpeg).autoLevel(),
      zune(jpeg).equalize(true),
      zune(jpeg).edge(),
      zune(jpeg).emboss(1, 1),
      zune(jpeg).despeckle(),
      zune(jpeg).bilateralBlur(7),
      zune(jpeg).roll(-10, 20),
    ];
    for (const p of pipelines) {
      const i = await info(p.png());
      assert.deepEqual([i.width, i.height], [388, 477]);
    }
  });

  test("splice and chop change the size", async () => {
    const s = await info(zune(jpeg).splice(10, 3, 5, 5, "red"));
    assert.deepEqual([s.width, s.height], [398, 480]);
    const c = await info(zune(jpeg).chop(10, 3, 5, 5));
    assert.deepEqual([c.width, c.height], [378, 474]);
    await assert.rejects(zune(jpeg).chop(1000, 0, 0, 0).toBuffer(), /nothing/);
  });

  test("roll wraps around", async () => {
    const white = { create: { width: 1, height: 1, channels: 3, background: "white" } };
    const { data, info: i } = await raw(solid(4, 1, "black").composite([{ input: white, left: 0, top: 0 }]).roll(1, 0));
    // the red of each pixel, whatever the number of channels
    const reds = [...data].filter((_, n) => n % i.channels === 0);
    assert.deepEqual(reds, [0, 255, 0, 0]);
  });
});

describe("drawing", () => {
  // a font that is usually installed, to test text with
  const fontFile = [
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/System/Library/Fonts/Supplemental/Arial.ttf",
    "/Library/Fonts/Arial.ttf",
    "C:\\Windows\\Fonts\\arial.ttf",
  ].find((file) => existsSync(file));

  test("draw runs ImageMagick's drawing language, in call order", async () => {
    const pixel = ({ data, info: i }, x) => [...data.subarray(x * i.channels, x * i.channels + 3)];
    const red = "fill red rectangle 0,0 4,9";

    // zune's own operations run in call order: drawn on the left, then rolled right
    const rolled = await raw(solid(20, 10, "white").draw(red).roll(10, 0));
    assert.deepEqual([rolled.info.width, rolled.info.height], [20, 10]);
    assert.deepEqual(pixel(rolled, 0), [255, 255, 255]);
    assert.deepEqual(pixel(rolled, 10), [255, 0, 0]);

    // sharp's methods too: drawn on the left, then flopped to the right
    const flopped = await raw(solid(20, 10, "white").draw(red).flop());
    assert.deepEqual(pixel(flopped, 0), [255, 255, 255]);
    assert.deepEqual(pixel(flopped, 19), [255, 0, 0]);

    await assert.rejects(solid(4, 4, "white").draw("fill red nonsense 1,1").toBuffer(), /nonsense/);
  });

  test("fromDrawing makes an image of the viewbox or the size given", async () => {
    const i = await info(fromDrawing("viewbox 0 0 30 20 circle 15,10 15,2"));
    assert.deepEqual([i.width, i.height, i.channels], [30, 20, 4]);
    const scaled = await info(fromDrawing("circle 5,5 5,1", { width: 10, height: 10, scale: 2, background: "white" }));
    assert.deepEqual([scaled.width, scaled.height, scaled.channels], [20, 20, 3]);
    assert.throws(() => fromDrawing("circle 5,5 5,1"), /size/);
  });

  test("text uses the fonts added", { skip: !fontFile && "no font installed to test with" }, async () => {
    clearFonts();
    assert.throws(() => solid(100, 40, "white").text("Hi"), /font/);
    const added = addFont(readFileSync(fontFile));
    assert.ok(added.family.length > 0 && added.weight >= 100, JSON.stringify(added));
    assert.equal(fonts().length, 1);
    const { data } = await raw(solid(100, 40, "white").text("Hi", { left: 5, top: 30, size: 24, fill: "black" }));
    assert.ok(data.some((v) => v < 128), "some text was drawn");
    assert.throws(() => solid(10, 10, "white").text("Hi", { font: "No Such Font" }), new RegExp(added.fullName));
    clearFonts();
    assert.equal(fonts().length, 0);
  });
});

describe("composite", () => {
  test("gravity, offsets and blend modes", async () => {
    const overlay = { input: { create: { width: 2, height: 2, channels: 4, background: "rgba(255,0,0,1)" } } };
    const base = () => solid(4, 4, "white");
    const at = async (layer, x, y) => {
      const { data, info: i } = await raw(base().composite([{ ...overlay, ...layer }]));
      const k = (y * i.width + x) * i.channels;
      return [...data.slice(k, k + 3)];
    };
    assert.deepEqual(await at({ gravity: "northwest" }, 0, 0), [255, 0, 0]);
    assert.deepEqual(await at({ gravity: "southeast" }, 3, 3), [255, 0, 0]);
    assert.deepEqual(await at({ top: 1, left: 2 }, 2, 1), [255, 0, 0]);
    assert.deepEqual(await at({ blend: "multiply", gravity: "northwest" }, 0, 0), [255, 0, 0]);
    assert.deepEqual(await at({ blend: "dest", gravity: "northwest" }, 0, 0), [255, 255, 255]);
  });

  test("every blend mode", async () => {
    const modes = ["clear", "source", "over", "in", "out", "atop", "dest", "dest-over", "dest-in", "dest-out",
      "dest-atop", "xor", "add", "saturate", "multiply", "screen", "overlay", "darken", "lighten", "colour-dodge",
      "color-dodge", "colour-burn", "color-burn", "hard-light", "soft-light", "difference", "exclusion"];
    const overlay = await solid(32, 32, "rgba(255,128,0,0.5)", 4).png().toBuffer();
    for (const blend of modes) {
      const i = await info(zune(jpeg).resize(64).composite([{ input: overlay, blend }]));
      assert.equal(i.width, 64, blend);
    }
    assert.throws(() => solid(4, 4, "white").composite([{ input: jpeg, blend: "glow" }]), /Unsupported blend/);
  });

  test("dest-over keeps an opaque image on top", async () => {
    const { data } = await raw(solid(2, 2, "white", 4).composite([{ input: { create: { width: 2, height: 2, channels: 4, background: "red" } }, blend: "dest-over" }]));
    assert.deepEqual([...data.slice(0, 4)], [255, 255, 255, 255]);
  });

  test("an overlay larger than the image is an error", async () => {
    await assert.rejects(solid(2, 2, "white").composite([{ input: jpeg }]).toBuffer(), /same dimensions or smaller/);
  });
});

describe("output", () => {
  const magic = { jpeg: [0xff, 0xd8], png: [0x89, 0x50], webp: [0x52, 0x49], gif: [0x47, 0x49], jxl: [0xff, 0x0a] };
  for (const [format, bytes] of Object.entries(magic)) {
    test(format, async () => {
      const { data, info: i } = await zune(jpeg).resize(64).toFormat(format).toBuffer({ resolveWithObject: true });
      assert.equal(i.format, format);
      assert.deepEqual([...data.slice(0, 2)], bytes);
      assert.equal(i.size, data.length);
    });
  }

  test("full size JXL encodes without threads", async () => {
    const i = await info(zune(jpeg).jxl());
    assert.deepEqual([i.format, i.width, i.height], ["jxl", 388, 477]);
  });

  test("JPEG quality changes the size", async () => {
    const small = await zune(jpeg).jpeg({ quality: 20 }).toBuffer();
    const large = await zune(jpeg).jpeg({ quality: 95 }).toBuffer();
    assert.ok(small.length < large.length);
  });

  test("the input format is kept by default", async () => {
    assert.equal((await info(zune(jpeg).resize(10))).format, "jpeg");
    assert.equal((await info(zune(gif))).format, "gif");
  });

  test("raw depth", async () => {
    const { data, info: i } = await zune(png16).raw({ depth: "ushort" }).toBuffer({ resolveWithObject: true });
    assert.equal(data.length, i.width * i.height * i.channels * 2);
  });

  test("unsupported formats and file output say so", async () => {
    assert.throws(() => zune(jpeg).avif(), /avif output is not supported/);
    assert.throws(() => zune(jpeg).toFile("x.png"), /toFile is not available/);
  });

  test("metadata is stripped unless kept", async () => {
    assert.equal((await zune(await zune(jpeg).toBuffer()).metadata()).exif, undefined);
    assert.ok((await zune(await zune(jpeg).keepMetadata().toBuffer()).metadata()).exif);
  });
});

describe("animation", () => {
  test("animated GIF in, animated GIF out, info has every page", async () => {
    const i = await info(zune(gif, { animated: true }).resize(32));
    assert.deepEqual([i.width, i.height, i.pageHeight, i.pages], [32, 32 * 120, 32, 120]);
  });

  test("loop and delay", async () => {
    const out = await zune(gif, { pages: 3 }).gif({ loop: 2, delay: [10, 20, 30] }).toBuffer();
    const m = await zune(out).metadata();
    assert.deepEqual([m.pages, m.loop, m.delay], [3, 2, [10, 20, 30]]);
  });

  test("page selects a frame; PNG keeps an animation as APNG", async () => {
    const one = await info(zune(gif, { page: 5 }).png());
    const out = await zune(gif, { pages: 3 }).png().toBuffer();
    assert.equal(one.height, 64);
    assert.equal((await zune(out).metadata()).pages, 3);
  });

  test("formats without animation get the first frame", async () => {
    const i = await info(zune(gif, { pages: 3 }).jpeg());
    assert.deepEqual([i.height, i.pages], [64, undefined]);
  });
});

describe("pipeline object", () => {
  test("clone keeps what came before and branches", async () => {
    const base = zune(jpeg).resize(100);
    const [a, b] = await Promise.all([info(base.clone().greyscale().png()), info(base.clone().webp())]);
    assert.deepEqual([a.format, a.width, b.format, b.width], ["png", 100, "webp", 100]);
  });

  test("methods return the pipeline, so separate calls work too", async () => {
    const p = zune(jpeg);
    p.resize(50);
    p.png();
    assert.deepEqual([(await info(p)).width, (await info(p)).format], [50, "png"]);
  });

  test("toBufferSync", () => {
    const { data, info: i } = zune(jpeg).resize(10).png().toBufferSync();
    assert.equal(i.width, 10);
    assert.equal(data[0], 0x89);
  });

  test("invalid arguments throw when the method is called", () => {
    assert.throws(() => zune(jpeg).resize(-1), /positive integer for width/);
    assert.throws(() => zune(jpeg).blur(0.1), /between 0.3 and 1000/);
    assert.throws(() => zune(jpeg).resize({ fit: "squash" }), /Unsupported fit/);
    assert.throws(() => zune(jpeg).extend({ extendWith: "wrap" }), /extendWith/);
  });

  test("formats and versions", () => {
    const f = formats();
    assert.equal(f.jpeg.output.buffer, true);
    assert.equal(f.heif.output.buffer, false);
    assert.match(versions().zune, /^\d+\.\d+\.\d+/);
  });

  test("concurrency is 1 in a build without threads", () => {
    assert.equal(concurrency(), 1);
  });
});
