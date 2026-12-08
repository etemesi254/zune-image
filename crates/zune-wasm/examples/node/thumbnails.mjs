// Make thumbnails with zune-wasm: no native code, no install scripts.
//
//   wasm-pack build --target nodejs --out-dir pkg-node   (from crates/zune-wasm)
//   node examples/node/thumbnails.mjs photo.jpg [more.png ...]
//
// Writes <name>.thumb.jpg and <name>.square.png next to each input and
// prints what it did.

import { createRequire } from "node:module";
import { readFile, writeFile } from "node:fs/promises";
import { fileURLToPath } from "node:url";
import path from "node:path";

const here = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const { zune } = require(path.join(here, "../../pkg-node/zune_wasm.js"));

const files = process.argv.slice(2);
if (files.length === 0) {
  console.error("usage: node examples/node/thumbnails.mjs <image> [<image> ...]");
  process.exit(1);
}

for (const file of files) {
  const input = await readFile(file);
  const meta = await zune(input).metadata();
  console.log(`${file}: ${meta.format} ${meta.width}x${meta.height}, ${meta.channels} channels` +
    (meta.pages > 1 ? `, ${meta.pages} pages` : ""));

  // one decode, two outputs: clone() branches the pipeline
  const base = zune(input, { autoOrient: true });
  const stem = file.replace(/\.[^.]+$/, "");

  const thumb = await base
    .clone()
    .resize(320, 320, { fit: "inside", withoutEnlargement: true })
    .flatten({ background: "#ffffff" })
    .jpeg({ quality: 82 })
    .toBuffer({ resolveWithObject: true });
  await writeFile(`${stem}.thumb.jpg`, thumb.data);
  console.log(`  -> ${stem}.thumb.jpg  ${thumb.info.width}x${thumb.info.height}, ${thumb.info.size} bytes`);

  const square = await base
    .clone()
    .resize(200, 200, { fit: "cover" })
    .sharpen()
    .png({ compressionLevel: 9 })
    .toBuffer({ resolveWithObject: true });
  await writeFile(`${stem}.square.png`, square.data);
  console.log(`  -> ${stem}.square.png  ${square.info.width}x${square.info.height}, ${square.info.size} bytes`);
}
