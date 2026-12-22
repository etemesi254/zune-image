/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Option objects taken from JavaScript, named as sharp names them, and their
//! TypeScript declarations.

use serde::de::DeserializeOwned;
use serde::Deserialize;
use js_sys::{Float32Array, Uint16Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::color::Rgba;

/// Read an options object, treating `undefined` and `null` as empty
pub fn parse<T: DeserializeOwned + Default>(value: &JsValue, what: &str) -> Result<T, JsError> {
    if value.is_undefined() || value.is_null() {
        return Ok(T::default());
    }
    serde_wasm_bindgen::from_value(value.clone())
        .map_err(|e| JsError::new(&format!("Invalid {what}: {e}")))
}

/// A number, or `true`/`false`
#[derive(Deserialize, Clone, Copy, Debug)]
#[serde(untagged)]
pub enum NumberOrBool {
    Number(f64),
    Bool(bool),
}

/// One delay for every frame, or one per frame, in milliseconds
#[derive(Deserialize, Clone, Debug)]
#[serde(untagged)]
pub enum Delay {
    All(f64),
    PerFrame(Vec<f64>),
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ConstructorOptions {
    pub fail_on: Option<String>,
    pub limit_input_pixels: Option<NumberOrBool>,
    pub auto_orient: Option<bool>,
    pub pages: Option<i64>,
    pub page: Option<u32>,
    pub animated: Option<bool>,
    pub raw: Option<RawOptions>,
    pub create: Option<CreateOptions>,
    pub jpeg_scale: Option<f64>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // some fields are accepted for compatibility with sharp and ignored
pub struct RawOptions {
    pub width: usize,
    pub height: usize,
    pub channels: u8,
    pub premultiplied: Option<bool>,
    pub page_height: Option<usize>,
    pub depth: Option<String>,
}

impl RawOptions {
    /// Take the depth from the type of the array, unless it is given
    pub fn with_depth_of(mut self, input: &JsValue) -> RawOptions {
        if self.depth.is_none() {
            if input.is_instance_of::<Uint16Array>() {
                self.depth = Some("ushort".to_string());
            } else if input.is_instance_of::<Float32Array>() {
                self.depth = Some("float".to_string());
            }
        }
        self
    }
}

/// Options of `fromFrames`
#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct AnimationOptions {
    pub delay: Option<Delay>,
    #[serde(rename = "loop")]
    pub loop_count: Option<f64>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct CreateOptions {
    pub width: usize,
    pub height: usize,
    pub channels: u8,
    pub background: Rgba,
    pub page_height: Option<usize>,
    pub noise: Option<serde::de::IgnoredAny>,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // some fields are accepted for compatibility with sharp and ignored
pub struct ResizeOptions {
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub fit: Option<String>,
    pub position: Option<String>,
    pub background: Option<Rgba>,
    pub kernel: Option<String>,
    pub without_enlargement: Option<bool>,
    pub without_reduction: Option<bool>,
    pub fast_shrink_on_load: Option<bool>,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExtendOptions {
    pub top: Option<f64>,
    pub left: Option<f64>,
    pub bottom: Option<f64>,
    pub right: Option<f64>,
    pub extend_with: Option<String>,
    pub background: Option<Rgba>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ExtractOptions {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // some fields are accepted for compatibility with sharp and ignored
pub struct TrimOptions {
    pub background: Option<Rgba>,
    pub threshold: Option<f32>,
    pub line_art: Option<bool>,
    pub margin: Option<f64>,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BackgroundOptions {
    pub background: Option<Rgba>,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // some fields are accepted for compatibility with sharp and ignored
pub struct AffineOptions {
    pub background: Option<Rgba>,
    pub idx: Option<f32>,
    pub idy: Option<f32>,
    pub odx: Option<f32>,
    pub ody: Option<f32>,
    pub interpolator: Option<String>,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // some fields are accepted for compatibility with sharp and ignored
pub struct SharpenOptions {
    pub sigma: Option<f32>,
    pub m1: Option<f32>,
    pub m2: Option<f32>,
    pub x1: Option<f32>,
    pub y2: Option<f32>,
    pub y3: Option<f32>,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // some fields are accepted for compatibility with sharp and ignored
pub struct BlurOptions {
    pub sigma: Option<f32>,
    pub precision: Option<String>,
    pub min_amplitude: Option<f32>,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct NegateOptions {
    pub alpha: Option<bool>,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct NormaliseOptions {
    pub lower: Option<f32>,
    pub upper: Option<f32>,
}

#[derive(Deserialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ConvolveKernel {
    pub width: usize,
    pub height: usize,
    pub kernel: Vec<f32>,
    pub scale: Option<f32>,
    pub offset: Option<f32>,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ThresholdOptions {
    pub greyscale: Option<bool>,
    pub grayscale: Option<bool>,
    pub method: Option<String>,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ModulateOptions {
    pub brightness: Option<f32>,
    pub saturation: Option<f32>,
    pub hue: Option<f32>,
    pub lightness: Option<f32>,
}

/// Options of one `composite` layer, apart from `input`
#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // some fields are accepted for compatibility with sharp and ignored
pub struct CompositeOptions {
    pub blend: Option<String>,
    pub gravity: Option<String>,
    pub top: Option<f64>,
    pub left: Option<f64>,
    pub tile: Option<bool>,
    pub premultiplied: Option<bool>,
    pub raw: Option<RawOptions>,
    pub animated: Option<bool>,
    pub auto_orient: Option<bool>,
}

/// The options of every output format; each format reads the ones it uses
#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
#[allow(dead_code)] // some fields are accepted for compatibility with sharp and ignored
pub struct FormatOptions {
    pub quality: Option<f64>,
    pub progressive: Option<bool>,
    pub compression_level: Option<f64>,
    pub effort: Option<f64>,
    pub lossless: Option<bool>,
    pub dither: Option<f64>,
    #[serde(rename = "loop")]
    pub loop_count: Option<f64>,
    pub delay: Option<Delay>,
    pub depth: Option<String>,
    pub optimise_coding: Option<bool>,
    pub optimize_coding: Option<bool>,
    pub intensity_target: Option<f32>,
    pub force: Option<bool>,
}

#[derive(Deserialize, Default, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ToBufferOptions {
    pub resolve_with_object: Option<bool>,
}

#[wasm_bindgen(typescript_custom_section)]
const TS_TYPES: &'static str = r##"
/** Image data: an encoded image, or raw pixels with the `raw` option. */
export type ZuneInput = Uint8Array | ArrayBuffer | Uint8ClampedArray | Uint16Array | Float32Array;

/** A CSS color string (`"#ff8800"`, `"rgba(255,136,0,0.5)"`, `"orange"`) or `{ r, g, b, alpha }` with channels 0-255 and alpha 0-1. */
export type Color = string | { r?: number; g?: number; b?: number; alpha?: number };

export interface RawOptions {
  width: number;
  height: number;
  /** 1 (grey), 2 (grey + alpha), 3 (RGB), 4 (RGBA), or up to 255 channels without a meaning */
  channels: number;
  /** Default: `"ushort"` for a `Uint16Array`, `"float"` for a `Float32Array`, else `"uchar"`. */
  depth?: "uchar" | "ushort" | "float";
  premultiplied?: boolean;
  /** Height of each frame when the raw pixels hold several stacked vertically */
  pageHeight?: number;
}

export interface CreateOptions {
  width: number;
  height: number;
  channels: 3 | 4;
  background: Color;
  pageHeight?: number;
}

export interface ZuneOptions {
  /** `"none"` or `"truncated"` decode damaged files as far as possible; `"error"` and `"warning"` (the default) reject them. */
  failOn?: "none" | "truncated" | "error" | "warning";
  /** Maximum width × height; default 268402689 (0x3FFF²). `0` or `false` removes the limit. */
  limitInputPixels?: number | boolean;
  /** Rotate and flip to the EXIF orientation. */
  autoOrient?: boolean;
  /** Number of frames to read, `-1` for all. Default 1. */
  pages?: number;
  /** First frame to read, zero based. Default 0. */
  page?: number;
  /** Read every frame, the same as `pages: -1`. */
  animated?: boolean;
  /** Decode JPEGs at a fraction of their size, in eighths: 0.125 to 1. Faster than resizing. */
  jpegScale?: number;
  raw?: RawOptions;
  create?: CreateOptions;
}

/** `percentage` (`width` and `height` are percentages) and `area` (`width` is the number of pixels) are not in sharp. */
export type Fit = "cover" | "contain" | "fill" | "inside" | "outside" | "percentage" | "area";
export type Position =
  | "centre" | "center" | "top" | "right top" | "right" | "right bottom" | "bottom" | "left bottom" | "left" | "left top"
  | "north" | "northeast" | "east" | "southeast" | "south" | "southwest" | "west" | "northwest"
  | "entropy" | "attention";
/** `box`, `bicubic`, `hermite`, `bspline` and `sinc` are not in sharp. */
export type Kernel = "nearest" | "linear" | "cubic" | "mitchell" | "lanczos2" | "lanczos3" | "mks2013" | "mks2021"
  | "box" | "bicubic" | "hermite" | "bspline" | "sinc";

export interface ResizeOptions {
  width?: number | null;
  height?: number | null;
  /** Default `"cover"`. */
  fit?: Fit;
  /** Default `"centre"`, for `cover` and `contain`. */
  position?: Position;
  /** Letterbox color for `contain`. Default black. */
  background?: Color;
  /** Default `"lanczos3"`. */
  kernel?: Kernel;
  withoutEnlargement?: boolean;
  withoutReduction?: boolean;
  fastShrinkOnLoad?: boolean;
}

export interface ExtendOptions {
  top?: number;
  left?: number;
  bottom?: number;
  right?: number;
  /** Default `"background"`. */
  extendWith?: "background" | "copy";
  background?: Color;
}

export interface Region {
  left: number;
  top: number;
  width: number;
  height: number;
}

export interface TrimOptions {
  /** Allowed difference from the top-left pixel, 0-255. Default 10. */
  threshold?: number;
  /** Pixels of the trimmed edge to keep. Default 0. */
  margin?: number;
}

export interface RotateOptions {
  /** Fill for the uncovered corners of non-right-angle rotations. Default black. */
  background?: Color;
}

export interface AffineOptions {
  /** The uncovered area: black or transparent. Default black. */
  background?: Color;
  /** Output displacements. */
  odx?: number;
  ody?: number;
}

export interface SharpenOptions {
  /** Gaussian sigma; without it a mild sharpen is used. */
  sigma?: number;
  /** Strength, as a multiple (2 = 200%). Default 2. */
  m2?: number;
  /** Differences below this (percent of full scale) are left alone. Default 2. */
  x1?: number;
}

export interface BlurOptions {
  /** Gaussian sigma, 0.3-1000. */
  sigma?: number;
}

export interface FlattenOptions {
  /** Default black. */
  background?: Color;
}

export interface NegateOptions {
  /** Negate alpha too. Default true. */
  alpha?: boolean;
}

export interface NormaliseOptions {
  /** Luminance percentile mapped to black. Default 1. */
  lower?: number;
  /** Luminance percentile mapped to white. Default 99. */
  upper?: number;
}

export interface Kernel2D {
  /** 3, 5 or 7, the same as `height`. */
  width: number;
  height: number;
  kernel: number[];
  /** Default: the sum of the kernel. */
  scale?: number;
}

export interface ThresholdOptions {
  /** Convert to single-channel greyscale first. Default true. */
  greyscale?: boolean;
  grayscale?: boolean;
  /** Default `"binary"`; the others are not in sharp. `truncate` lowers what is above the threshold to it, `toZero` makes what is below it black. */
  method?: "binary" | "binaryInverse" | "truncate" | "toZero";
}

export type SpatialOperation = "contrast" | "maximum" | "gradient" | "minimum" | "mean";
export type TransferFunction =
  | "srgb" | "rec709" | "gamma22" | "gamma28" | "smpte428" | "log100" | "log100sqrt10" | "bt1361" | "smpte240"
  | "iec61966" | "linear" | "pq" | "hlg";
export type ColorProfile =
  | "srgb" | "adobe-rgb" | "display-p3" | "display-p3-pq" | "bt2020" | "dci-p3" | "acescg" | "lab";

export interface AnimationOptions {
  /** Milliseconds each frame is shown, for all or one per frame. Default 100. */
  delay?: number | number[];
  /** Times to play the animation, 0 (the default) for forever. */
  loop?: number;
}

export interface ModulateOptions {
  /** Luminance multiplier. */
  brightness?: number;
  /** Chroma multiplier. */
  saturation?: number;
  /** Hue rotation in degrees. */
  hue?: number;
  /** Luminance addition. */
  lightness?: number;
}

export type Blend =
  | "clear" | "source" | "over" | "in" | "out" | "atop" | "dest" | "dest-over" | "dest-in" | "dest-out" | "dest-atop" | "xor"
  | "add" | "saturate" | "multiply" | "screen" | "overlay" | "darken" | "lighten" | "colour-dodge" | "color-dodge"
  | "colour-burn" | "color-burn" | "hard-light" | "soft-light" | "difference" | "exclusion";
export type Gravity = "centre" | "center" | "north" | "northeast" | "east" | "southeast" | "south" | "southwest" | "west" | "northwest";

export interface OverlayOptions {
  input: ZuneInput | { create: CreateOptions };
  /** Default `"over"`. */
  blend?: Blend;
  /** Default `"centre"`; ignored when `top` and `left` are given. */
  gravity?: Gravity;
  top?: number;
  left?: number;
  /** Repeat the overlay across the image. */
  tile?: boolean;
  raw?: RawOptions;
  animated?: boolean;
  autoOrient?: boolean;
}

export interface JpegOptions { quality?: number; progressive?: boolean; optimiseCoding?: boolean; optimizeCoding?: boolean; chromaSubsampling?: string; mozjpeg?: boolean; force?: boolean }
export interface PngOptions { compressionLevel?: number; progressive?: boolean; adaptiveFiltering?: boolean; palette?: boolean; quality?: number; effort?: number; colours?: number; colors?: number; dither?: number; force?: boolean }
export interface WebpOptions { quality?: number; lossless?: boolean; effort?: number; loop?: number; delay?: number | number[]; force?: boolean }
export interface TiffOptions { effort?: number; force?: boolean }
export interface GifOptions { effort?: number; dither?: number; loop?: number; delay?: number | number[]; colours?: number; colors?: number; reuse?: boolean; progressive?: boolean; force?: boolean }
export interface JxlOptions { intensityTarget?: number; quality?: number; distance?: number; lossless?: boolean; effort?: number; loop?: number; delay?: number | number[]; force?: boolean }
export interface RawOutputOptions { depth?: "uchar" | "ushort" | "float" }
export type FormatName = "jpeg" | "jpg" | "png" | "webp" | "gif" | "tiff" | "tga" | "jxl" | "qoi" | "ppm" | "bmp" | "hdr" | "farbfeld" | "raw";
export type FormatOptions = JpegOptions & PngOptions & WebpOptions & GifOptions & TiffOptions & JxlOptions & RawOutputOptions;

export interface OutputInfo {
  format: string;
  size: number;
  width: number;
  height: number;
  channels: number;
  premultiplied: boolean;
  /** For animations: height of one frame */
  pageHeight?: number;
  /** For animations: number of frames */
  pages?: number;
  trimOffsetLeft?: number;
  trimOffsetTop?: number;
}

export interface ToBufferOptions {
  /** Resolve with `{ data, info }` instead of the bytes alone */
  resolveWithObject?: boolean;
}

/** `toBuffer`, merged into the `Zune` class */
export interface Zune {
  /**
   * Run the pipeline. Resolves with the encoded bytes, or with
   * `{ data, info }` when `resolveWithObject` is set.
   */
  toBuffer(options: { resolveWithObject: true }): Promise<OutputResult>;
  toBuffer(options?: { resolveWithObject?: false } | null): Promise<Uint8Array>;
}

export interface OutputResult {
  data: Uint8Array;
  info: OutputInfo;
}

export interface Metadata {
  format?: string;
  mediaType?: string;
  size?: number;
  width: number;
  height: number;
  space: string;
  channels: number;
  depth: "uchar" | "ushort" | "float";
  hasAlpha: boolean;
  hasProfile: boolean;
  isProgressive?: boolean;
  isPalette?: boolean;
  orientation?: number;
  pages?: number;
  pageHeight?: number;
  loop?: number;
  delay?: number[];
  bitsPerSample?: number;
  chromaSubsampling?: string;
  density?: number;
  resolutionUnit?: "inch" | "cm";
  background?: { r: number; g: number; b: number };
  icc?: Uint8Array;
  exif?: Uint8Array;
  xmp?: Uint8Array;
  xmpAsString?: string;
  /** The size after `autoOrient()` */
  autoOrient: { width: number; height: number };
}

export interface ChannelStats {
  min: number;
  max: number;
  sum: number;
  squaresSum: number;
  mean: number;
  stdev: number;
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
}

export interface Stats {
  channels: ChannelStats[];
  isOpaque: boolean;
  entropy: number;
  sharpness: number;
  dominant: { r: number; g: number; b: number };
}
"##;

/// Convert a Rust value to a plain JavaScript object
pub fn to_js<T: serde::Serialize>(value: &T) -> Result<JsValue, JsError> {
    value
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|e| JsError::new(&e.to_string()))
}
