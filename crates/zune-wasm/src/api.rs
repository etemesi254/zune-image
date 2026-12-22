/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! The `Zune` class: a chainable image pipeline in the style of sharp,
//! running zune_imageprocs operations.

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::{Array, ArrayBuffer, Object, Promise, Reflect, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use zune_core::colorspace::ColorSpace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::OperationsTrait;
use zune_imageprocs::auto_orient::AutoOrient;
use zune_imageprocs::threshold::ThresholdMethod;

use crate::color::Rgba;
use crate::geometry::{ExtendMode, Fit, ResizeSpec};
use crate::input::{Input, Source};
use crate::ops::{blend, gravity, kernel, ChannelSelect, Layer, Op, Target};
use crate::options::{
    self, AffineOptions, BackgroundOptions, BlurOptions, CompositeOptions, ConstructorOptions,
    ConvolveKernel, ExtendOptions, ExtractOptions, FormatOptions, ModulateOptions, NegateOptions,
    NormaliseOptions, ResizeOptions, SharpenOptions, ThresholdOptions, ToBufferOptions,
    TrimOptions,
};
use crate::output::{encode, Info, OutFormat, Output};
use crate::pipeline::{Baton, Report};

// Argument types, declared as imported JS types so the generated TypeScript
// names them (and marks optional ones with `?`); values pass through as is
#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "AffineOptions")]
    pub type AffineoptionsArg;
    #[wasm_bindgen(typescript_type = "boolean | FlattenOptions")]
    pub type BooleanFlattenoptionsArg;
    #[wasm_bindgen(typescript_type = "boolean | NegateOptions")]
    pub type BooleanNegateoptionsArg;
    #[wasm_bindgen(typescript_type = "boolean | NormaliseOptions")]
    pub type BooleanNormaliseoptionsArg;
    #[wasm_bindgen(typescript_type = "number | 'red' | 'green' | 'blue' | 'alpha'")]
    pub type ChannelNameArg;
    #[wasm_bindgen(typescript_type = "Color")]
    pub type ColorArg;
    #[wasm_bindgen(typescript_type = "FormatName | { id: FormatName }")]
    pub type FormatArgArg;
    #[wasm_bindgen(typescript_type = "FormatOptions")]
    pub type FormatoptionsArg;
    #[wasm_bindgen(typescript_type = "GifOptions")]
    pub type GifoptionsArg;
    #[wasm_bindgen(typescript_type = "TiffOptions")]
    pub type TiffoptionsArg;
    #[wasm_bindgen(typescript_type = "JpegOptions")]
    pub type JpegoptionsArg;
    #[wasm_bindgen(typescript_type = "JxlOptions")]
    pub type JxloptionsArg;
    #[wasm_bindgen(typescript_type = "Kernel2D")]
    pub type Kernel2DArg;
    #[wasm_bindgen(typescript_type = "ModulateOptions")]
    pub type ModulateoptionsArg;
    #[wasm_bindgen(typescript_type = "number")]
    pub type NumberArg;
    #[wasm_bindgen(typescript_type = "number[][]")]
    pub type MatrixArg;
    #[wasm_bindgen(typescript_type = "number | boolean | BlurOptions")]
    pub type NumberBooleanBluroptionsArg;
    #[wasm_bindgen(typescript_type = "number | ExtendOptions")]
    pub type NumberExtendoptionsArg;
    #[wasm_bindgen(typescript_type = "number | null")]
    pub type NumberNullArg;
    #[wasm_bindgen(typescript_type = "number | null | ResizeOptions")]
    pub type NumberNullResizeoptionsArg;
    #[wasm_bindgen(typescript_type = "number[] | number[][]")]
    pub type AffineMatrixArg;
    #[wasm_bindgen(typescript_type = "number | number[]")]
    pub type NumberOrArrayArg;
    #[wasm_bindgen(typescript_type = "OverlayOptions[]")]
    pub type OverlayoptionsArg;
    #[wasm_bindgen(typescript_type = "PngOptions")]
    pub type PngoptionsArg;
    #[wasm_bindgen(typescript_type = "RawOutputOptions")]
    pub type RawoutputoptionsArg;
    #[wasm_bindgen(typescript_type = "Region")]
    pub type RegionArg;
    #[wasm_bindgen(typescript_type = "ResizeOptions")]
    pub type ResizeoptionsArg;
    #[wasm_bindgen(typescript_type = "RotateOptions")]
    pub type RotateoptionsArg;
    #[wasm_bindgen(typescript_type = "ZuneInput | ZuneOptions")]
    pub type ZuneInputOrOptionsArg;
    #[wasm_bindgen(typescript_type = "SharpenOptions")]
    pub type SharpenoptionsArg;
    #[wasm_bindgen(typescript_type = "ZuneOptions")]
    pub type ZuneoptionsArg;
    #[wasm_bindgen(typescript_type = "ThresholdOptions")]
    pub type ThresholdoptionsArg;
    #[wasm_bindgen(typescript_type = "ToBufferOptions")]
    pub type TobufferoptionsArg;
    #[wasm_bindgen(typescript_type = "TrimOptions")]
    pub type TrimoptionsArg;
    #[wasm_bindgen(typescript_type = "WebpOptions")]
    pub type WebpoptionsArg;
}

/// An optional argument as a `JsValue`, `undefined` when left out
pub fn optional<T: Into<JsValue>>(value: Option<T>) -> JsValue {
    value.map(Into::into).unwrap_or(JsValue::UNDEFINED)
}

/// What a pipeline does: its input, operations and output
#[derive(Clone)]
pub struct State {
    pub input: Input,
    pub baton: Baton,
    pub output: Output,
}

/// An image processing pipeline, with an API in the style of sharp.
///
/// Create one with `zune()` or `new Zune(...)`, chain
/// operations, then call `toBuffer()`. Methods return the same pipeline, so
/// both chaining and calling methods one after another on a variable work.
#[wasm_bindgen]
#[derive(Clone)]
pub struct Zune {
    state: Rc<RefCell<State>>,
}

pub fn err(message: impl AsRef<str>) -> JsError {
    JsError::new(message.as_ref())
}

pub fn image_err(e: ImageErrors) -> JsError {
    JsError::new(&format!("{e:?}").trim_end().replace("\n", " "))
}

/// The bytes of a `Uint8Array`, `ArrayBuffer` or other typed array
pub fn bytes_of(value: &JsValue) -> Option<Vec<u8>> {
    if let Some(array) = value.dyn_ref::<Uint8Array>() {
        return Some(array.to_vec());
    }
    if let Some(buffer) = value.dyn_ref::<ArrayBuffer>() {
        return Some(Uint8Array::new(buffer).to_vec());
    }
    if ArrayBuffer::is_view(value) {
        let buffer = Reflect::get(value, &"buffer".into()).ok()?;
        let offset = Reflect::get(value, &"byteOffset".into()).ok()?.as_f64()? as u32;
        let length = Reflect::get(value, &"byteLength".into()).ok()?.as_f64()? as u32;
        return Some(Uint8Array::new_with_byte_offset_and_length(&buffer, offset, length).to_vec());
    }
    None
}

/// An optional number argument
fn opt_number(value: &JsValue, name: &str) -> Result<Option<f64>, JsError> {
    if value.is_undefined() || value.is_null() {
        return Ok(None);
    }
    match value.as_f64() {
        Some(v) if v.is_finite() => Ok(Some(v)),
        _ => Err(err(format!(
            "Expected a number for {name} but received {value:?}"
        ))),
    }
}

pub fn positive_integer(v: f64, name: &str) -> Result<usize, JsError> {
    if v.fract() == 0.0 && (1.0..=100_000_000.0).contains(&v) {
        Ok(v as usize)
    } else {
        Err(err(format!(
            "Expected positive integer for {name} but received {v}"
        )))
    }
}

pub fn non_negative_integer(v: f64, name: &str) -> Result<usize, JsError> {
    if v.fract() == 0.0 && (0.0..=100_000_000.0).contains(&v) {
        Ok(v as usize)
    } else {
        Err(err(format!(
            "Expected non-negative integer for {name} but received {v}"
        )))
    }
}

pub fn in_range(v: f64, lo: f64, hi: f64, name: &str) -> Result<f32, JsError> {
    if v.is_finite() && v >= lo && v <= hi {
        Ok(v as f32)
    } else {
        Err(err(format!(
            "Expected number between {lo} and {hi} for {name} but received {v}"
        )))
    }
}

/// `true` unless the argument is `false`
fn flag(value: Option<bool>) -> bool {
    value.unwrap_or(true)
}

/// Read a composite / joinChannel input: bytes, or `{ create: ... }`
pub fn read_overlay(
    input: &JsValue, raw: Option<options::RawOptions>, animated: bool,
) -> Result<Image, JsError> {
    let mut constructor = ConstructorOptions {
        raw,
        animated: Some(animated),
        ..ConstructorOptions::default()
    };
    let source = if let Some(bytes) = bytes_of(input) {
        match constructor.raw.take() {
            Some(raw) => Source::Raw(Rc::new(bytes), raw.with_depth_of(input)),
            None => Source::Encoded(Rc::new(bytes)),
        }
    } else if input.is_object() {
        let parsed: ConstructorOptions = options::parse(input, "composite input")?;
        match parsed.create {
            Some(create) => Source::Create(create),
            None => return Err(err("Expected input to be image bytes or { create }")),
        }
    } else if input.is_string() {
        return Err(err(
            "File paths are not supported in WebAssembly; pass the file's bytes",
        ));
    } else {
        return Err(err("Unsupported composite input"));
    };
    Input::new(source, &constructor)
        .map_err(err)?
        .decode()
        .map_err(image_err)
}

impl Zune {
    pub fn from_input(input: Input) -> Zune {
        Zune::from_state(State {
            input,
            baton: Baton::default(),
            output: Output::default(),
        })
    }

    fn from_state(state: State) -> Zune {
        Zune {
            state: Rc::new(RefCell::new(state)),
        }
    }

    /// Change the pipeline's options and return it
    pub fn with(&self, f: impl FnOnce(&mut State)) -> Zune {
        f(&mut self.state.borrow_mut());
        self.clone()
    }

    /// Set (or with `None`, clear) one operation of the pipeline
    fn slot(&self, field: fn(&mut Baton) -> &mut Option<Op>, op: Option<Op>) -> Zune {
        self.with(|s| *field(&mut s.baton) = op)
    }

    fn set_output(&self, format: OutFormat, options: FormatOptions) -> Zune {
        let mut state = self.state.borrow_mut();
        state.output.format = Some(format);
        state.output.options = options;
        drop(state);
        self.clone()
    }

    /// Decode the input and apply the operations
    pub fn process(&self) -> Result<(Image, Report), ImageErrors> {
        let state = self.state.borrow().clone();
        let mut image = state.input.decode()?;
        let report = state.baton.run(&mut image, state.input.auto_orient)?;
        Ok((image, report))
    }

    /// Run the pipeline: decode, apply the operations, encode
    fn run(&self) -> Result<(Vec<u8>, Info), JsError> {
        let (image, report) = self.process().map_err(image_err)?;
        let mut state = self.state.borrow().clone();
        state.output.raw_depth = state.baton.depth;
        let default_format = if state.input.is_raw() {
            OutFormat::Raw
        } else {
            match state.input.format() {
                Some(f) if f.has_encoder() => OutFormat::Encoded(f),
                _ => OutFormat::parse("png").map_err(err)?,
            }
        };
        let (data, mut info) = encode(image, &state.output, default_format).map_err(image_err)?;
        if let Some((left, top)) = report.trim_offset {
            info.trim_offset_left = Some(left);
            info.trim_offset_top = Some(top);
        }
        Ok((data, info))
    }

    fn result_object(data: Vec<u8>, info: &Info) -> Result<JsValue, JsError> {
        let object = Object::new();
        Reflect::set(&object, &"data".into(), &Uint8Array::from(&data[..]))
            .map_err(|_| err("Could not build the result"))?;
        Reflect::set(&object, &"info".into(), &options::to_js(info)?)
            .map_err(|_| err("Could not build the result"))?;
        Ok(object.into())
    }
}

/// Settle a result as a promise
pub fn promise(result: Result<JsValue, JsError>) -> Promise {
    match result {
        Ok(value) => Promise::resolve(&value),
        Err(e) => Promise::reject(&JsValue::from(e)),
    }
}

/// Create a pipeline: `zune(input, options)`.
///
/// `input` is an encoded image (`Uint8Array`, `ArrayBuffer`, Node `Buffer`),
/// raw pixels with `options.raw`, or left out with `options.create`. The
/// options object may also come first: `zune({ create: { ... } })`.
#[wasm_bindgen(js_name = zune)]
pub fn zune_fn(
    input: Option<ZuneInputOrOptionsArg>, options: Option<ZuneoptionsArg>,
) -> Result<Zune, JsError> {
    Zune::new(input, options)
}

#[wasm_bindgen]
impl Zune {
    /// Create a pipeline; the same as `zune(input, options)`
    #[wasm_bindgen(constructor)]
    pub fn new(
        input: Option<ZuneInputOrOptionsArg>, options: Option<ZuneoptionsArg>,
    ) -> Result<Zune, JsError> {
        let input = optional(input);
        let options = optional(options);
        let (input, options) =
            if bytes_of(&input).is_none() && input.is_object() && options.is_undefined() {
                (JsValue::UNDEFINED, input)
            } else {
                (input, options)
            };
        if input.is_string() {
            return Err(err(
                "File paths are not supported in WebAssembly; pass the file's bytes",
            ));
        }
        let mut opts: ConstructorOptions = options::parse(&options, "options")?;
        let source = match bytes_of(&input) {
            Some(bytes) => match opts.raw.take() {
                Some(raw) => Source::Raw(Rc::new(bytes), raw.with_depth_of(&input)),
                None => Source::Encoded(Rc::new(bytes)),
            },
            None if !(input.is_undefined() || input.is_null()) => {
                return Err(err(
                    "Unsupported input: expected a Uint8Array, ArrayBuffer or typed array",
                ))
            }
            None => match opts.create.take() {
                Some(create) => {
                    if create.noise.is_some() {
                        return Err(err("create.noise is not supported"));
                    }
                    positive_integer(create.width as f64, "create.width")?;
                    positive_integer(create.height as f64, "create.height")?;
                    Source::Create(create)
                }
                None => return Err(err("Expected input bytes, or options.create")),
            },
        };
        let input = Input::new(source, &opts).map_err(err)?;
        Ok(Zune::from_input(input))
    }

    /// A copy of this pipeline, with the same input and operations so far;
    /// changes to one do not affect the other
    #[wasm_bindgen(js_name = clone)]
    pub fn clone_pipeline(&self) -> Zune {
        Zune::from_state(self.state.borrow().clone())
    }

    // ---------------------------------------------------------------- resize

    /// Resize to `width` x `height`. One may be left out (or `null`) to keep
    /// the aspect ratio; the options pick how the image fits (default
    /// `cover`). Only the last `resize` of a pipeline is used.
    pub fn resize(
        &self, width: Option<NumberNullResizeoptionsArg>, height: Option<NumberNullArg>,
        options: Option<ResizeoptionsArg>,
    ) -> Result<Zune, JsError> {
        let width = optional(width);
        let height = optional(height);
        let options = optional(options);
        let mut o: ResizeOptions = if width.is_object() {
            options::parse(&width, "resize options")?
        } else {
            options::parse(&options, "resize options")?
        };
        if !width.is_object() {
            if let Some(w) = opt_number(&width, "width")? {
                o.width = Some(w);
            }
            if let Some(h) = opt_number(&height, "height")? {
                o.height = Some(h);
            }
        }
        let spec = ResizeSpec {
            width: o.width.map(|w| positive_integer(w, "width")).transpose()?,
            height: o
                .height
                .map(|h| positive_integer(h, "height"))
                .transpose()?,
            fit: Fit::parse(o.fit.as_deref().unwrap_or("cover")).map_err(err)?,
            position: gravity(o.position.as_deref().unwrap_or("centre")).map_err(err)?,
            background: o.background.unwrap_or(Rgba::BLACK),
            kernel: kernel(o.kernel.as_deref().unwrap_or("lanczos3")).map_err(err)?,
            without_enlargement: o.without_enlargement.unwrap_or(false),
            without_reduction: o.without_reduction.unwrap_or(false),
        };
        Ok(self.with(|s| s.baton.set_resize(spec)))
    }

    /// Add pixels around the edges: one number for every edge, or
    /// `{ top, left, bottom, right, extendWith, background }`
    pub fn extend(&self, extend: Option<NumberExtendoptionsArg>) -> Result<Zune, JsError> {
        let extend = optional(extend);
        let o: ExtendOptions = if let Some(n) = extend.as_f64() {
            ExtendOptions {
                top: Some(n),
                left: Some(n),
                bottom: Some(n),
                right: Some(n),
                ..ExtendOptions::default()
            }
        } else {
            options::parse(&extend, "extend")?
        };
        let side = |v: Option<f64>, name: &str| non_negative_integer(v.unwrap_or(0.0), name);
        let sides = [
            side(o.left, "left")?,
            side(o.top, "top")?,
            side(o.right, "right")?,
            side(o.bottom, "bottom")?,
        ];
        Ok(self.slot(
            |b| &mut b.extend,
            Some(Op::Extend {
                sides,
                mode: ExtendMode::parse(o.extend_with.as_deref().unwrap_or("background"))
                    .map_err(err)?,
                background: o.background.unwrap_or(Rgba::BLACK),
            }),
        ))
    }

    /// Crop to `{ left, top, width, height }`. Before `resize` it crops the
    /// input, after it the resized image.
    pub fn extract(&self, region: RegionArg) -> Result<Zune, JsError> {
        let region: JsValue = region.into();
        let o: ExtractOptions = serde_wasm_bindgen::from_value(region)
            .map_err(|e| err(format!("Invalid extract region: {e}")))?;
        let op = Op::Extract {
            left: non_negative_integer(o.left, "left")?,
            top: non_negative_integer(o.top, "top")?,
            width: positive_integer(o.width, "width")?,
            height: positive_integer(o.height, "height")?,
        };
        Ok(self.with(|s| s.baton.set_extract(op)))
    }

    /// Remove edges that match the top-left pixel, within `threshold`
    /// (0-255, default 10), keeping `margin` pixels
    pub fn trim(&self, options: Option<TrimoptionsArg>) -> Result<Zune, JsError> {
        let options = optional(options);
        let o: TrimOptions = options::parse(&options, "trim options")?;
        let threshold = match o.threshold {
            None => 10.0,
            Some(t) if t >= 0.0 && t.is_finite() => t,
            Some(t) => {
                return Err(err(format!(
                    "Expected positive number for threshold but received {t}"
                )))
            }
        };
        if o.background.is_some() {
            return Err(err(
                "trim background is not supported; the top-left pixel is used",
            ));
        }
        let op = Op::Trim {
            threshold: threshold as f32,
            margin: non_negative_integer(o.margin.unwrap_or(0.0), "margin")?,
        };
        Ok(self.with(|s| s.baton.set_trim(op)))
    }

    // ------------------------------------------------------------- operation

    /// Rotate by `angle` degrees clockwise; without an angle, orient by EXIF
    /// like `autoOrient()`. Only the last `rotate` of a pipeline is used.
    pub fn rotate(
        &self, angle: Option<NumberArg>, options: Option<RotateoptionsArg>,
    ) -> Result<Zune, JsError> {
        let angle = optional(angle);
        let options = optional(options);
        match opt_number(&angle, "angle")? {
            None => Ok(self.with(|s| s.input.auto_orient = true)),
            Some(a) => {
                let o: BackgroundOptions = options::parse(&options, "rotate options")?;
                let background = o.background.unwrap_or(Rgba::BLACK);
                Ok(self.with(|s| s.baton.set_rotate(a, background)))
            }
        }
    }

    /// Rotate and flip as the EXIF orientation says, before anything else
    #[wasm_bindgen(js_name = autoOrient)]
    pub fn auto_orient(&self) -> Zune {
        self.with(|s| s.input.auto_orient = true)
    }

    /// Mirror vertically (upside down); before any rotation
    pub fn flip(&self, flip: Option<bool>) -> Zune {
        self.with(|s| s.baton.flip = flag(flip))
    }

    /// Mirror horizontally (left to right); before any rotation
    pub fn flop(&self, flop: Option<bool>) -> Zune {
        self.with(|s| s.baton.flop = flag(flop))
    }

    /// Apply a 2x2 affine matrix `[a, b, c, d]` (or `[[a, b], [c, d]]`),
    /// with `odx` and `ody`. The uncovered area is black, or transparent
    /// with a transparent `background`.
    pub fn affine(
        &self, matrix: AffineMatrixArg, options: Option<AffineoptionsArg>,
    ) -> Result<Zune, JsError> {
        let matrix: JsValue = matrix.into();
        let options = optional(options);
        let flat: Vec<f32> = match serde_wasm_bindgen::from_value::<Vec<Vec<f32>>>(matrix.clone()) {
            Ok(rows) => rows.concat(),
            Err(_) => serde_wasm_bindgen::from_value::<Vec<f32>>(matrix).map_err(|_| {
                err("Expected an array of 4 numbers or a 2x2 array for the affine matrix")
            })?,
        };
        if flat.len() != 4 {
            return Err(err(
                "Expected an array of 4 numbers or a 2x2 array for the affine matrix",
            ));
        }
        let o: AffineOptions = options::parse(&options, "affine options")?;
        if let Some(bg) = o.background {
            let black = bg.red() == 0.0 && bg.green() == 0.0 && bg.blue() == 0.0;
            if !(black || bg.alpha() == 0.0) {
                return Err(err(
                    "affine supports a black or transparent background only",
                ));
            }
        }
        if o.idx.unwrap_or(0.0) != 0.0 || o.idy.unwrap_or(0.0) != 0.0 {
            return Err(err("affine idx and idy are not supported"));
        }
        Ok(self.slot(
            |b| &mut b.affine,
            Some(Op::Affine {
                matrix: [flat[0], flat[1], flat[2], flat[3]],
                odx: o.odx.unwrap_or(0.0),
                ody: o.ody.unwrap_or(0.0),
            }),
        ))
    }

    /// Sharpen: without options a fast, mild 3x3 sharpen; with `sigma` an
    /// unsharp mask
    pub fn sharpen(&self, options: Option<SharpenoptionsArg>) -> Result<Zune, JsError> {
        let options = optional(options);
        let o: SharpenOptions = options::parse(&options, "sharpen options")?;
        match o.sigma {
            None => Ok(self.slot(|b| &mut b.sharpen, Some(Op::SharpenMild))),
            Some(sigma) => Ok(self.slot(
                |b| &mut b.sharpen,
                Some(Op::Sharpen {
                    sigma: in_range(f64::from(sigma), 0.000_001, 10.0, "sigma")?,
                    threshold: o.x1.unwrap_or(2.0),
                    amount: o.m2.unwrap_or(2.0),
                }),
            )),
        }
    }

    /// Median filter over a `size` x `size` square (default 3)
    pub fn median(&self, size: Option<f64>) -> Result<Zune, JsError> {
        Ok(self.slot(
            |b| &mut b.median,
            Some(Op::Median(positive_integer(size.unwrap_or(3.0), "size")?)),
        ))
    }

    /// Blur: without arguments a fast 3x3 box blur; with a sigma (a number or
    /// `{ sigma }`) a Gaussian blur; `false` does nothing
    pub fn blur(&self, options: Option<NumberBooleanBluroptionsArg>) -> Result<Zune, JsError> {
        let options = optional(options);
        if options.as_bool() == Some(false) {
            return Ok(self.slot(|b| &mut b.blur, None));
        }
        let sigma = if let Some(s) = options.as_f64() {
            Some(s)
        } else if options.is_object() {
            let o: BlurOptions = options::parse(&options, "blur options")?;
            o.sigma.map(f64::from)
        } else {
            None
        };
        match sigma {
            None => Ok(self.slot(|b| &mut b.blur, Some(Op::BlurBox))),
            Some(s) => Ok(self.slot(
                |b| &mut b.blur,
                Some(Op::BlurGaussian(in_range(s, 0.3, 1000.0, "sigma")?)),
            )),
        }
    }

    /// Grow light areas by `width` pixels (default 1)
    pub fn dilate(&self, width: Option<f64>) -> Result<Zune, JsError> {
        Ok(self.slot(
            |b| &mut b.dilate,
            Some(Op::Dilate(positive_integer(width.unwrap_or(1.0), "width")?)),
        ))
    }

    /// Shrink light areas by `width` pixels (default 1)
    pub fn erode(&self, width: Option<f64>) -> Result<Zune, JsError> {
        Ok(self.slot(
            |b| &mut b.erode,
            Some(Op::Erode(positive_integer(width.unwrap_or(1.0), "width")?)),
        ))
    }

    /// Merge alpha onto a background (default black) and remove it
    pub fn flatten(&self, options: Option<BooleanFlattenoptionsArg>) -> Result<Zune, JsError> {
        let options = optional(options);
        if options.as_bool() == Some(false) {
            return Ok(self.with(|s| s.baton.flatten = None));
        }
        let o: BackgroundOptions = if options.is_object() {
            options::parse(&options, "flatten options")?
        } else {
            BackgroundOptions::default()
        };
        Ok(self.with(|s| s.baton.flatten = Some(o.background.unwrap_or(Rgba::BLACK))))
    }

    /// Not available in zune
    pub fn unflatten(&self) -> Result<Zune, JsError> {
        Err(err("unflatten is not supported"))
    }

    /// Gamma correction by `gamma / gammaOut`, before resizing. Both 1.0 to
    /// 3.0; `gamma` defaults to 2.2 and `gammaOut` to `gamma`, which leaves
    /// the image as it is.
    pub fn gamma(
        &self, gamma: Option<f64>, #[wasm_bindgen(js_name = "gammaOut")] gamma_out: Option<f64>,
    ) -> Result<Zune, JsError> {
        let g = in_range(gamma.unwrap_or(2.2), 1.0, 3.0, "gamma")?;
        let out = match gamma_out {
            None => g,
            Some(v) => in_range(v, 1.0, 3.0, "gammaOut")?,
        };
        Ok(self.with(|s| s.baton.gamma = Some(g / out)))
    }

    /// Invert colors, and alpha unless `{ alpha: false }`
    pub fn negate(&self, options: Option<BooleanNegateoptionsArg>) -> Result<Zune, JsError> {
        let options = optional(options);
        if options.as_bool() == Some(false) {
            return Ok(self.slot(|b| &mut b.negate, None));
        }
        let o: NegateOptions = if options.is_object() {
            options::parse(&options, "negate options")?
        } else {
            NegateOptions::default()
        };
        Ok(self.slot(
            |b| &mut b.negate,
            Some(Op::Negate {
                alpha: flag(o.alpha),
            }),
        ))
    }

    /// Stretch luminance so the `lower` percentile (default 1) becomes black
    /// and the `upper` one (default 99) white
    pub fn normalise(&self, options: Option<BooleanNormaliseoptionsArg>) -> Result<Zune, JsError> {
        let options = optional(options);
        if options.as_bool() == Some(false) {
            return Ok(self.slot(|b| &mut b.normalise, None));
        }
        let o: NormaliseOptions = if options.is_object() {
            options::parse(&options, "normalise options")?
        } else {
            NormaliseOptions::default()
        };
        let lower = in_range(f64::from(o.lower.unwrap_or(1.0)), 0.0, 99.0, "lower")?;
        let upper = in_range(f64::from(o.upper.unwrap_or(99.0)), 1.0, 100.0, "upper")?;
        if lower >= upper {
            return Err(err("Expected lower to be less than upper"));
        }
        Ok(self.slot(|b| &mut b.normalise, Some(Op::Normalise { lower, upper })))
    }

    /// Alternative spelling of `normalise`
    pub fn normalize(&self, options: Option<BooleanNormaliseoptionsArg>) -> Result<Zune, JsError> {
        self.normalise(options)
    }

    /// Not available in zune
    pub fn clahe(&self, options: Option<JsValue>) -> Result<Zune, JsError> {
        let _ = options;
        Err(err("clahe is not supported"))
    }

    /// Convolve with a kernel `{ width, height, kernel, scale, offset }`.
    /// Width and height are 3 to 1001; `scale` defaults to the kernel's sum.
    pub fn convolve(&self, kernel: Kernel2DArg) -> Result<Zune, JsError> {
        let kernel: JsValue = kernel.into();
        let k: ConvolveKernel = serde_wasm_bindgen::from_value(kernel)
            .map_err(|e| err(format!("Invalid convolution kernel: {e}")))?;
        if k.kernel.len() != k.width * k.height {
            return Err(err(format!(
                "Expected {} kernel values for {}x{} but received {}",
                k.width * k.height,
                k.width,
                k.height,
                k.kernel.len()
            )));
        }
        if k.width != k.height || !matches!(k.width, 3 | 5 | 7) {
            return Err(err("Only 3x3, 5x5 and 7x7 kernels are supported"));
        }
        if k.offset.unwrap_or(0.0) != 0.0 {
            return Err(err("A kernel offset is not supported"));
        }
        let sum: f32 = k.kernel.iter().sum();
        let scale = k.scale.unwrap_or(if sum == 0.0 { 1.0 } else { sum });
        if scale == 0.0 {
            return Err(err("Expected a non-zero kernel scale"));
        }
        Ok(self.slot(
            |b| &mut b.convolve,
            Some(Op::Convolve {
                kernel: k.kernel,
                scale,
            }),
        ))
    }

    /// Pixels at or above `threshold` (default 128) become white, others
    /// black; greyscale first unless `{ greyscale: false }`
    pub fn threshold(
        &self, threshold: Option<f64>, options: Option<ThresholdoptionsArg>,
    ) -> Result<Zune, JsError> {
        let options = optional(options);
        let t = in_range(threshold.unwrap_or(128.0), 0.0, 255.0, "threshold")?;
        let o: ThresholdOptions = options::parse(&options, "threshold options")?;
        let method = match o.method.as_deref() {
            None | Some("binary") => ThresholdMethod::Binary,
            Some("binaryInverse") => ThresholdMethod::BinaryInv,
            Some("truncate") => ThresholdMethod::ThreshTrunc,
            Some("toZero") => ThresholdMethod::ThreshToZero,
            Some(other) => return Err(err(format!("Unsupported threshold method {other:?}"))),
        };
        Ok(self.slot(
            |b| &mut b.threshold,
            Some(Op::Threshold {
                threshold: t,
                greyscale: flag(o.greyscale.or(o.grayscale)),
                method,
            }),
        ))
    }

    /// Not available in zune
    pub fn boolean(
        &self, operand: Option<JsValue>, operator: Option<JsValue>, options: Option<JsValue>,
    ) -> Result<Zune, JsError> {
        let _ = operand;
        let _ = operator;
        let _ = options;
        Err(err("boolean is not supported"))
    }

    /// `a * pixel + b`, per channel with arrays; `b` in 0-255 units
    pub fn linear(
        &self, a: Option<NumberOrArrayArg>, b: Option<NumberOrArrayArg>,
    ) -> Result<Zune, JsError> {
        let a = optional(a);
        let b = optional(b);
        let values = |v: &JsValue, name: &str| -> Result<Vec<f32>, JsError> {
            if v.is_undefined() || v.is_null() {
                Ok(Vec::new())
            } else if let Some(n) = v.as_f64() {
                Ok(vec![n as f32])
            } else {
                serde_wasm_bindgen::from_value(v.clone()).map_err(|_| {
                    err(format!(
                        "Expected a number or an array of numbers for {name}"
                    ))
                })
            }
        };
        Ok(self.slot(
            |b| &mut b.linear,
            Some(Op::Linear {
                a: values(&a, "a")?,
                b: values(&b, "b")?,
            }),
        ))
    }

    /// Recombine channels with a 3x3 (RGB) or 4x4 (RGBA) matrix
    pub fn recomb(&self, matrix: MatrixArg) -> Result<Zune, JsError> {
        let matrix: JsValue = matrix.into();
        let rows: Vec<Vec<f32>> = serde_wasm_bindgen::from_value(matrix)
            .map_err(|_| err("Expected a 3x3 or 4x4 array of numbers for recomb"))?;
        let size = rows.len();
        if !(size == 3 || size == 4) || rows.iter().any(|r| r.len() != size) {
            return Err(err("Expected a 3x3 or 4x4 array of numbers for recomb"));
        }
        Ok(self.slot(|b| &mut b.recomb, Some(Op::Recomb(rows))))
    }

    /// Change brightness and saturation (multipliers), hue (degrees) and
    /// lightness (added), in CIE LCh
    pub fn modulate(&self, options: Option<ModulateoptionsArg>) -> Result<Zune, JsError> {
        let options = optional(options);
        let o: ModulateOptions = options::parse(&options, "modulate options")?;
        let positive = |v: Option<f32>, name: &str| -> Result<f32, JsError> {
            match v {
                None => Ok(1.0),
                Some(x) if x >= 0.0 && x.is_finite() => Ok(x),
                Some(x) => Err(err(format!(
                    "Expected non-negative number for {name} but received {x}"
                ))),
            }
        };
        Ok(self.slot(
            |b| &mut b.modulate,
            Some(Op::Modulate {
                brightness: positive(o.brightness, "brightness")?,
                saturation: positive(o.saturation, "saturation")?,
                hue: o.hue.unwrap_or(0.0),
                lightness: o.lightness.unwrap_or(0.0),
            }),
        ))
    }

    // ---------------------------------------------------------------- colour

    /// Tint with a color, keeping each pixel's lightness
    pub fn tint(&self, color: ColorArg) -> Result<Zune, JsError> {
        let color: JsValue = color.into();
        let c: Rgba =
            serde_wasm_bindgen::from_value(color).map_err(|e| err(format!("Invalid tint: {e}")))?;
        Ok(self.slot(|b| &mut b.tint, Some(Op::Tint(c))))
    }

    /// Convert to greyscale, keeping three identical channels
    pub fn greyscale(&self, greyscale: Option<bool>) -> Zune {
        self.with(|s| s.baton.greyscale = flag(greyscale))
    }

    /// Alternative spelling of `greyscale`
    pub fn grayscale(&self, grayscale: Option<bool>) -> Zune {
        self.greyscale(grayscale)
    }

    /// Accepted for compatibility; zune processes in the image's own
    /// colorspace and converts as each operation needs
    #[wasm_bindgen(js_name = pipelineColourspace)]
    pub fn pipeline_colourspace(
        &self, #[wasm_bindgen(js_name = "colourspace")] _colourspace: Option<String>,
    ) -> Zune {
        self.clone()
    }

    /// Alternative spelling of `pipelineColourspace`
    #[wasm_bindgen(js_name = pipelineColorspace)]
    pub fn pipeline_colorspace(&self, colorspace: Option<String>) -> Zune {
        self.pipeline_colourspace(colorspace)
    }

    /// Set the output colorspace: `srgb`, `rgb`, `rgb16`, `b-w`, `grey16`,
    /// `cmyk`, or for `raw()` output `bgr`, `bgra`, `argb`, `hsl` or `hsv`
    /// (use `toDepth("float")` with the last two)
    #[wasm_bindgen(js_name = toColourspace)]
    pub fn to_colourspace(&self, colourspace: String) -> Result<Zune, JsError> {
        let target = match colourspace.as_str() {
            "srgb" | "rgb" => Target::Srgb,
            "rgb16" => Target::Rgb16,
            "b-w" => Target::BlackWhite,
            "grey16" => Target::Grey16,
            "cmyk" => Target::Cmyk,
            "bgr" => Target::Other(ColorSpace::BGR),
            "bgra" => Target::Other(ColorSpace::BGRA),
            "argb" => Target::Other(ColorSpace::ARGB),
            "hsl" => Target::Other(ColorSpace::HSL),
            "hsv" => Target::Other(ColorSpace::HSV),
            other => return Err(err(format!("Unsupported colourspace {other:?}"))),
        };
        Ok(self.with(|s| s.baton.colourspace = Some(target)))
    }

    /// Alternative spelling of `toColourspace`
    #[wasm_bindgen(js_name = toColorspace)]
    pub fn to_colorspace(&self, colorspace: String) -> Result<Zune, JsError> {
        self.to_colourspace(colorspace)
    }

    // --------------------------------------------------------------- channel

    /// Remove the alpha channel, if any
    #[wasm_bindgen(js_name = removeAlpha)]
    pub fn remove_alpha(&self) -> Zune {
        self.with(|s| s.baton.remove_alpha = true)
    }

    /// Add an alpha channel of `alpha` (0 to 1, default 1) if missing
    #[wasm_bindgen(js_name = ensureAlpha)]
    pub fn ensure_alpha(&self, alpha: Option<f64>) -> Result<Zune, JsError> {
        let alpha = in_range(alpha.unwrap_or(1.0), 0.0, 1.0, "alpha")?;
        Ok(self.with(|s| s.baton.ensure_alpha = Some(alpha)))
    }

    /// Keep one channel: an index or `red`, `green`, `blue`, `alpha`
    #[wasm_bindgen(js_name = extractChannel)]
    pub fn extract_channel(&self, channel: ChannelNameArg) -> Result<Zune, JsError> {
        let channel: JsValue = channel.into();
        let select = if let Some(i) = channel.as_f64() {
            ChannelSelect::Index(non_negative_integer(i, "channel")?)
        } else {
            match channel.as_string().as_deref() {
                Some("red") => ChannelSelect::Index(0),
                Some("green") => ChannelSelect::Index(1),
                Some("blue") => ChannelSelect::Index(2),
                Some("alpha") => ChannelSelect::Alpha,
                _ => return Err(err("Expected a channel index or red, green, blue or alpha")),
            }
        };
        Ok(self.with(|s| s.baton.extract_channel = Some(select)))
    }

    /// Not available in zune
    #[wasm_bindgen(js_name = joinChannel)]
    pub fn join_channel(
        &self, images: Option<JsValue>, options: Option<JsValue>,
    ) -> Result<Zune, JsError> {
        let _ = images;
        let _ = options;
        Err(err("joinChannel is not supported"))
    }

    /// Not available in zune
    pub fn bandbool(&self, op: Option<JsValue>) -> Result<Zune, JsError> {
        let _ = op;
        Err(err("bandbool is not supported"))
    }

    // ------------------------------------------------------------- composite

    /// Draw images over this one, in order. Each is
    /// `{ input, blend, gravity, top, left, tile, ... }`.
    pub fn composite(&self, images: OverlayoptionsArg) -> Result<Zune, JsError> {
        let images: JsValue = images.into();
        let array: Array = images
            .dyn_into()
            .map_err(|_| err("Expected an array of images to composite"))?;
        let mut layers = Vec::new();
        for item in array.iter() {
            let input = Reflect::get(&item, &"input".into())
                .map_err(|_| err("Expected an input to composite"))?;
            let o: CompositeOptions = options::parse(&item, "composite options")?;
            let position = match (o.left, o.top) {
                (Some(left), Some(top)) => Some((left.round() as i64, top.round() as i64)),
                (None, None) => None,
                _ => return Err(err("Expected both left and top to be set")),
            };
            let mut image = read_overlay(&input, o.raw.clone(), o.animated.unwrap_or(false))?;
            if o.auto_orient.unwrap_or(false) {
                AutoOrient.execute(&mut image).map_err(image_err)?;
            }
            layers.push(Layer {
                image,
                blend: blend(o.blend.as_deref().unwrap_or("over")).map_err(err)?,
                gravity: gravity(o.gravity.as_deref().unwrap_or("centre")).map_err(err)?,
                position,
                tile: o.tile.unwrap_or(false),
            });
        }
        Ok(self.with(|s| s.baton.composite = layers))
    }

    // ---------------------------------------------------------------- output

    /// Keep EXIF, ICC, XMP and IPTC metadata (stripped by default)
    #[wasm_bindgen(js_name = keepMetadata)]
    pub fn keep_metadata(&self) -> Zune {
        self.state.borrow_mut().output.keep_metadata = true;
        self.clone()
    }

    /// Keep metadata; `orientation` and `density` options are accepted and
    /// ignored
    #[wasm_bindgen(js_name = withMetadata)]
    pub fn with_metadata(&self, options: Option<JsValue>) -> Zune {
        let _ = options;
        self.keep_metadata()
    }

    /// Keep EXIF metadata
    #[wasm_bindgen(js_name = keepExif)]
    pub fn keep_exif(&self) -> Zune {
        self.keep_metadata()
    }

    /// Keep the ICC profile
    #[wasm_bindgen(js_name = keepIccProfile)]
    pub fn keep_icc_profile(&self) -> Zune {
        self.keep_metadata()
    }

    /// Accepted for compatibility; there is no time limit
    pub fn timeout(&self, options: Option<JsValue>) -> Zune {
        let _ = options;
        self.clone()
    }

    /// Set the output format by name, with its options
    #[wasm_bindgen(js_name = toFormat)]
    pub fn to_format(
        &self, format: FormatArgArg, options: Option<FormatoptionsArg>,
    ) -> Result<Zune, JsError> {
        let format: JsValue = format.into();
        let options = optional(options);
        let name = match format.as_string() {
            Some(name) => name,
            None => Reflect::get(&format, &"id".into())
                .ok()
                .and_then(|v| v.as_string())
                .ok_or_else(|| err("Expected a format name"))?,
        };
        let o: FormatOptions = options::parse(&options, "format options")?;
        Ok(self.set_output(OutFormat::parse(&name).map_err(err)?, o))
    }

    fn format(&self, name: &str, options: JsValue) -> Result<Zune, JsError> {
        let o: FormatOptions = options::parse(&options, "format options")?;
        if let Some(q) = o.quality {
            in_range(q, 1.0, 100.0, "quality")?;
        }
        Ok(self.set_output(OutFormat::parse(name).map_err(err)?, o))
    }

    /// Output JPEG: `quality` (default 80), `progressive`
    pub fn jpeg(&self, options: Option<JpegoptionsArg>) -> Result<Zune, JsError> {
        let options = optional(options);
        self.format("jpeg", options)
    }

    /// Output PNG: `compressionLevel` 0-9 (default 6)
    pub fn png(&self, options: Option<PngoptionsArg>) -> Result<Zune, JsError> {
        let options = optional(options);
        self.format("png", options)
    }

    /// Output WebP (zune's WebP encoder is lossless)
    pub fn webp(&self, options: Option<WebpoptionsArg>) -> Result<Zune, JsError> {
        let options = optional(options);
        self.format("webp", options)
    }

    /// Output GIF, animated for animations: `effort` 1-10 (default 7),
    /// `dither` (default 1, 0 turns it off), `loop`, `delay`
    pub fn gif(&self, options: Option<GifoptionsArg>) -> Result<Zune, JsError> {
        let options = optional(options);
        self.format("gif", options)
    }

    /// Output JPEG XL (zune's encoder is lossless)
    pub fn jxl(&self, options: Option<JxloptionsArg>) -> Result<Zune, JsError> {
        let options = optional(options);
        self.format("jxl", options)
    }

    /// Not available in zune
    pub fn avif(&self, options: Option<JsValue>) -> Result<Zune, JsError> {
        let _ = options;
        Err(err("avif output is not supported"))
    }

    /// Not available in zune
    pub fn heif(&self, options: Option<JsValue>) -> Result<Zune, JsError> {
        let _ = options;
        Err(err("heif output is not supported"))
    }

    /// Output TIFF, compressed with Deflate: `effort` 0-9 (default 4)
    pub fn tiff(&self, options: Option<TiffoptionsArg>) -> Result<Zune, JsError> {
        let options = optional(options);
        self.format("tiff", options)
    }

    /// Output raw pixels, interleaved, frames stacked vertically: `depth`
    /// `uchar` (default), `ushort` or `float`
    pub fn raw(&self, options: Option<RawoutputoptionsArg>) -> Result<Zune, JsError> {
        let options = optional(options);
        self.format("raw", options)
    }

    /// Not available in WebAssembly: use `toBuffer()` and write the bytes
    #[wasm_bindgen(js_name = toFile)]
    pub fn to_file(&self, path: Option<JsValue>) -> Result<Promise, JsError> {
        let _ = path;
        Err(err(
            "toFile is not available in WebAssembly; use toBuffer() and write the bytes",
        ))
    }

    /// Run the pipeline. Resolves with the encoded bytes, or with
    /// `{ data, info }` when `resolveWithObject` is set.
    #[wasm_bindgen(js_name = toBuffer, skip_typescript)]
    pub fn to_buffer(&self, options: Option<TobufferoptionsArg>) -> Promise {
        let options = optional(options);
        promise((|| {
            let o: ToBufferOptions = options::parse(&options, "toBuffer options")?;
            let (data, info) = self.run()?;
            if o.resolve_with_object.unwrap_or(false) {
                Zune::result_object(data, &info)
            } else {
                Ok(Uint8Array::from(&data[..]).into())
            }
        })())
    }

    /// Run the pipeline. Resolves with `{ data, info }`.
    #[wasm_bindgen(js_name = toUint8Array, unchecked_return_type = "Promise<OutputResult>")]
    pub fn to_uint8_array(&self) -> Promise {
        promise(
            self.run()
                .and_then(|(data, info)| Zune::result_object(data, &info)),
        )
    }

    /// Run the pipeline now, returning `{ data, info }` without a promise.
    /// Handy in Web Workers and scripts.
    #[wasm_bindgen(js_name = toBufferSync, unchecked_return_type = "OutputResult")]
    pub fn to_buffer_sync(&self) -> Result<JsValue, JsError> {
        let (data, info) = self.run()?;
        Zune::result_object(data, &info)
    }

    /// Information about the input, read from its header where possible
    #[wasm_bindgen(unchecked_return_type = "Promise<Metadata>")]
    pub fn metadata(&self) -> Promise {
        promise((|| {
            let input = self.state.borrow().input.clone();
            let meta = input.metadata().map_err(image_err)?;
            let value = options::to_js(&meta)?;
            let set = |key: &str, v: &JsValue| {
                Reflect::set(&value, &key.into(), v)
                    .map_err(|_| err("Could not build the metadata"))
            };
            for (key, bytes) in [("icc", &meta.icc), ("exif", &meta.exif), ("xmp", &meta.xmp)] {
                if let Some(bytes) = bytes {
                    set(key, &Uint8Array::from(&bytes[..]).into())?;
                }
            }
            if let Some(xmp) = &meta.xmp {
                set(
                    "xmpAsString",
                    &String::from_utf8_lossy(xmp).into_owned().into(),
                )?;
            }
            Ok(value)
        })())
    }

    /// Statistics of the input's pixels (not of the processed image)
    #[wasm_bindgen(unchecked_return_type = "Promise<Stats>")]
    pub fn stats(&self) -> Promise {
        promise((|| {
            let input = self.state.borrow().input.clone();
            let stats = input.stats().map_err(image_err)?;
            options::to_js(&stats)
        })())
    }
}
