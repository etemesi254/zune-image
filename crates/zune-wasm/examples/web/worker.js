// Image processing off the main thread. The page posts
//   { id, type: "metadata", bytes }            -> { id, metadata }
//   { id, type: "process", bytes, settings }   -> { id, data, info, ms }
// and gets { id, error } if something fails.

import init, { zune } from "../../pkg-web/zune_wasm.js";
import { buildPipeline } from "./pipeline.js";

const ready = init();

self.onmessage = async ({ data: { id, type, bytes, settings } }) => {
  try {
    await ready;
    if (type === "metadata") {
      self.postMessage({ id, metadata: await zune(bytes).metadata() });
      return;
    }
    const started = performance.now();
    // toBufferSync runs right away, which is what a worker wants
    const { data, info } = buildPipeline(zune, bytes, settings).toBufferSync();
    self.postMessage({ id, data, info, ms: performance.now() - started }, [data.buffer]);
  } catch (error) {
    self.postMessage({ id, error: String(error?.message ?? error) });
  }
};
