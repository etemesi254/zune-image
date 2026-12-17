// Turn the page's settings into a zune pipeline. Shared by the worker and
// usable on its own: `buildPipeline(zune, bytes, settings)`.

export const defaults = {
  width: 640,
  height: 0,
  fit: "inside",
  rotate: 0,
  flip: false,
  flop: false,
  greyscale: false,
  blur: 0,
  sharpen: false,
  brightness: 1,
  saturation: 1,
  hue: 0,
  format: "webp",
  quality: 80,
};

export function buildPipeline(zune, bytes, settings = {}) {
  const s = { ...defaults, ...settings };
  // read every frame of an animation, so a GIF stays animated
  let p = zune(bytes, { animated: s.format === "gif", autoOrient: true });

  if (s.width > 0 || s.height > 0) {
    p = p.resize(s.width || null, s.height || null, { fit: s.fit, withoutEnlargement: true });
  }
  if (s.rotate) p = p.rotate(s.rotate, { background: "#00000000" });
  if (s.flip) p = p.flip();
  if (s.flop) p = p.flop();
  if (s.greyscale) p = p.greyscale();
  if (s.blur > 0) p = p.blur(Math.max(0.3, s.blur));
  if (s.sharpen) p = p.sharpen();
  if (s.brightness !== 1 || s.saturation !== 1 || s.hue !== 0) {
    p = p.modulate({ brightness: s.brightness, saturation: s.saturation, hue: s.hue });
  }

  switch (s.format) {
    case "jpeg":
      return p.flatten({ background: "#ffffff" }).jpeg({ quality: s.quality });
    case "png":
      return p.png({ compressionLevel: 6 });
    case "gif":
      return p.gif();
    case "jxl":
      return p.jxl();
    default:
      return p.webp({ quality: s.quality });
  }
}
