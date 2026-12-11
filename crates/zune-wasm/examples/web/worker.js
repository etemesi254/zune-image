// Image processing off the main thread. The page posts
//   { id, type: "metadata", bytes }            -> { id, metadata }
//   { id, type: "process", bytes, settings }   -> { id, data, info, ms, threads }
// and gets { id, error } if something fails.
//
// With a `threads` build in pkg-web-threads and a cross-origin isolated page
// (served by serve.py), operations run on a pool of Web Workers, one per core.
// Otherwise the single-threaded pkg-web build is used.

import { buildPipeline } from "./pipeline.js";

const THREADED = "../../pkg-web-threads/zune_wasm.js";
const SINGLE = "../../pkg-web/zune_wasm.js";

async function load() {
  // shared WebAssembly memory needs cross-origin isolation
  if (self.crossOriginIsolated) {
    try {
      const pkg = await import(THREADED);
      await pkg.default();
      await pkg.initThreadPool(navigator.hardwareConcurrency);
      return pkg;
    } catch {
      // no threaded build here: fall back to the single-threaded one
    }
  }
  const pkg = await import(SINGLE);
  await pkg.default();
  return pkg;
}

const ready = load();

self.onmessage = async ({ data: { id, type, bytes, settings } }) => {
  try {
    const { zune, concurrency } = await ready;
    if (type === "metadata") {
      self.postMessage({ id, metadata: await zune(bytes).metadata() });
      return;
    }
    const started = performance.now();
    // toBufferSync runs right away, which is what a worker wants
    const { data, info } = buildPipeline(zune, bytes, settings).toBufferSync();
    const ms = performance.now() - started;
    self.postMessage({ id, data, info, ms, threads: concurrency() }, [data.buffer]);
  } catch (error) {
    self.postMessage({ id, error: String(error?.message ?? error) });
  }
};
