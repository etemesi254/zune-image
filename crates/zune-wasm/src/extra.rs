/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! What zune_imageprocs and zune_image offer that sharp has no method for, so
//! that everything the Rust library does is available from JavaScript.
//!
//! Unlike sharp's methods, which set one step of a fixed pipeline each, these
//! operations are [`Step`]s: they run in the order they are called, and can be
//! called more than once. They come after sharp's steps, just before the
//! conversion to the output colorspace and depth.

use std::rc::Rc;

use js_sys::{Array, Promise};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;
use zune_core::bit_depth::BitDepth;
use zune_image::channel_mask::ChannelMask;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::metadata::AlphaState;
use zune_image::traits::OperationsTrait;
use zune_imageprocs::append::{Append, AppendDirection};
use zune_imageprocs::average::AverageSequence;
use zune_imageprocs::bilateral_blur::BilateralBlur;
use zune_imageprocs::bilateral_filter::BilateralFilter;
use zune_imageprocs::blend::Blend;
use zune_imageprocs::box_blur::BoxBlur;
use zune_imageprocs::brighten::Brighten;
use zune_imageprocs::color_matrix::ColorMatrix;
use zune_imageprocs::color_transform::{ColorProfiles, ColorTransform, IccTransform};
use zune_imageprocs::contrast::Contrast;
use zune_imageprocs::despeckle::Despeckle;
use zune_imageprocs::edge::{Edge, Emboss};
use zune_imageprocs::equalize::Equalize;
use zune_imageprocs::exposure::Exposure;
use zune_imageprocs::fx::Fx;
use zune_imageprocs::hald_clut::HaldClut;
use zune_imageprocs::level::{AutoLevel, Level};
use zune_imageprocs::mirror::{Mirror, MirrorMode};
use zune_imageprocs::premul_alpha::PremultiplyAlpha;
use zune_imageprocs::roll::Roll;
use zune_imageprocs::scharr::Scharr;
use zune_imageprocs::smush::{Smush, SmushDirection};
use zune_imageprocs::sobel::Sobel;
use zune_imageprocs::spatial::SpatialOps;
use zune_imageprocs::spatial_ops::SpatialOperations;
use zune_imageprocs::splice::{Chop, Splice};
use zune_imageprocs::stretch_contrast::StretchContrast;
use zune_imageprocs::transfer_curve::{ConversionType, TransferCurve, TransferFunction};
use zune_imageprocs::transpose::Transpose;

use crate::api::{
    bytes_of, ColorArg, err, image_err, in_range, non_negative_integer, optional, positive_integer, promise,
    read_overlay, Zune,
};
use crate::color::Rgba;
use crate::input::{Input, Source};
use crate::options::{self, ConstructorOptions, Delay};
use crate::output::set_delays;

/// One operation, run in the order it was called
pub type Step = Rc<dyn Fn(&mut Image) -> Result<(), ImageErrors>>;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "ZuneInput | { create: CreateOptions }")]
    pub type ImageArg;
    #[wasm_bindgen(typescript_type = "(ZuneInput | { create: CreateOptions })[]")]
    pub type ImagesArg;
    #[wasm_bindgen(typescript_type = "'horizontal' | 'vertical'")]
    pub type DirectionArg;
    #[wasm_bindgen(typescript_type = "SpatialOperation")]
    pub type SpatialArg;
    #[wasm_bindgen(typescript_type = "'top' | 'bottom' | 'left' | 'right'")]
    pub type MirrorArg;
    #[wasm_bindgen(typescript_type = "TransferFunction")]
    pub type TransferArg;
    #[wasm_bindgen(typescript_type = "'toLinear' | 'toGamma'")]
    pub type TransferDirectionArg;
    #[wasm_bindgen(typescript_type = "ColorProfile")]
    pub type ProfileArg;
    #[wasm_bindgen(typescript_type = "number[][]")]
    pub type ColorMatrixArg;
    #[wasm_bindgen(typescript_type = "'uchar' | 'ushort' | 'float'")]
    pub type DepthArg;
    #[wasm_bindgen(typescript_type = "Uint8Array | ArrayBuffer")]
    pub type BytesArg;
    #[wasm_bindgen(typescript_type = "AnimationOptions")]
    pub type AnimationArg;
}

/// The string an argument has to be
fn text(value: impl Into<JsValue>, name: &str) -> Result<String, JsError> {
    let value: JsValue = value.into();
    value
        .as_string()
        .ok_or_else(|| err(format!("Expected a string for {name} but received {value:?}")))
}

/// One of a list of names
fn one_of<T: Copy>(name: &str, what: &str, values: &[(&str, T)]) -> Result<T, JsError> {
    values.iter().find(|(n, _)| *n == name).map(|(_, v)| *v).ok_or_else(|| {
        let names: Vec<&str> = values.iter().map(|(n, _)| *n).collect();
        err(format!("Expected {what} to be one of {} but received {name:?}", names.join(", ")))
    })
}

pub fn parse_depth(name: &str) -> Result<BitDepth, JsError> {
    one_of(
        name,
        "depth",
        &[
            ("uchar", BitDepth::Eight),
            ("ushort", BitDepth::Sixteen),
            ("float", BitDepth::Float32),
        ],
    )
}

fn direction_is_horizontal(direction: Option<DirectionArg>) -> Result<bool, JsError> {
    match direction {
        None => Ok(true),
        Some(d) => {
            let d = text(d, "direction")?;
            one_of(&d, "direction", &[("horizontal", true), ("vertical", false)])
        }
    }
}

fn read_images(images: ImagesArg) -> Result<Vec<Image>, JsError> {
    let images: JsValue = images.into();
    let array: Array = images.dyn_into().map_err(|_| err("Expected an array of images"))?;
    array.iter().map(|image| read_overlay(&image, None, false)).collect()
}

/// `other` in the colorspace and depth of `image`, as operations on two images need
fn matching(other: &Image, image: &Image) -> Result<Image, ImageErrors> {
    let mut other = other.clone();
    if other.depth() != image.depth() {
        other.convert_depth(image.depth())?;
    }
    if other.colorspace() != image.colorspace() {
        other.convert_color(image.colorspace())?;
    }
    Ok(other)
}

/// Run an operation on a stack: the image and others converted to be like it
fn run_stack(
    image: &mut Image, others: &[Image], op: &dyn OperationsTrait,
) -> Result<(), ImageErrors> {
    let mut stack = vec![image.clone()];
    for other in others {
        stack.push(matching(other, image)?);
    }
    op.execute_multiple(&mut stack)?;
    *image = stack
        .pop()
        .ok_or(ImageErrors::GenericStr("The operation left no image"))?;
    Ok(())
}

impl Zune {
    pub(crate) fn step(
        &self, step: impl Fn(&mut Image) -> Result<(), ImageErrors> + 'static,
    ) -> Result<Zune, JsError> {
        Ok(self.with(|s| s.baton.extra.push(Rc::new(step))))
    }

    pub(crate) fn operation(&self, op: impl OperationsTrait + 'static) -> Result<Zune, JsError> {
        self.step(move |image| op.execute(image))
    }

    /// A pipeline that starts from an image in memory
    pub(crate) fn from_image(image: Image) -> Result<Zune, JsError> {
        let options = ConstructorOptions { animated: Some(true), ..Default::default() };
        Ok(Zune::from_input(
            Input::new(Source::Image(Rc::new(image)), &options).map_err(err)?,
        ))
    }
}

#[wasm_bindgen]
impl Zune {
    // ------------------------------------------------------- tone and colour

    /// Zune operation: `(sample - blackPoint) * exposure`. An exposure of 1
    /// changes nothing, 2 doubles the brightness; `blackPoint` is 0 to 1.
    pub fn exposure(
        &self, exposure: f64,
        #[wasm_bindgen(js_name = "blackPoint")] black_point: Option<f64>,
    ) -> Result<Zune, JsError> {
        let black = in_range(black_point.unwrap_or(0.0), 0.0, 1.0, "blackPoint")?;
        self.operation(Exposure::new(exposure as f32, black))
    }

    /// Zune operation: add `amount` to every sample, -1 (black) to 1 (white)
    pub fn brighten(&self, amount: f64) -> Result<Zune, JsError> {
        self.operation(Brighten::new(in_range(amount, -1.0, 1.0, "amount")?))
    }

    /// Zune operation: change the contrast, -255 (flat grey) to 255
    pub fn contrast(&self, amount: f64) -> Result<Zune, JsError> {
        self.operation(Contrast::new(in_range(amount, -255.0, 255.0, "amount")?))
    }

    /// Zune operation: map `lower`..`upper` (0 to 255) to the full range
    #[wasm_bindgen(js_name = stretchContrast)]
    pub fn stretch_contrast(&self, lower: f64, upper: f64) -> Result<Zune, JsError> {
        let lower = in_range(lower, 0.0, 255.0, "lower")?;
        let upper = in_range(upper, 0.0, 255.0, "upper")?;
        if lower >= upper {
            return Err(err("Expected lower to be less than upper"));
        }
        self.step(move |image| {
            let scale = image.depth().white_level() / 255.0;
            StretchContrast::new(lower * scale, upper * scale).execute(image)
        })
    }

    /// Zune operation: make `black` black and `white` white (0 to 1) and
    /// stretch the values between them, with a `gamma` (default 1). With
    /// `inverse` it does the opposite: black becomes `black` and white
    /// `white`. ImageMagick's `-level` and `+level`.
    pub fn level(
        &self, black: f64, white: f64, gamma: Option<f64>, inverse: Option<bool>,
    ) -> Result<Zune, JsError> {
        let gamma = gamma.unwrap_or(1.0);
        if !(black.is_finite() && white.is_finite() && gamma.is_finite() && gamma > 0.0) {
            return Err(err("Expected finite black and white points and a positive gamma"));
        }
        let level = if inverse.unwrap_or(false) {
            Level::inverse(black, white, gamma)
        } else {
            Level::new(black, white, gamma)
        };
        self.operation(level)
    }

    /// Zune operation: stretch the darkest value to black and the lightest to
    /// white, all channels together or, with `perChannel`, each on its own.
    /// ImageMagick's `-auto-level`.
    #[wasm_bindgen(js_name = autoLevel)]
    pub fn auto_level(
        &self, #[wasm_bindgen(js_name = "perChannel")] per_channel: Option<bool>,
    ) -> Result<Zune, JsError> {
        self.operation(AutoLevel::new().per_channel(per_channel.unwrap_or(false)))
    }

    /// Zune operation: histogram equalization, of the brightness or, with
    /// `perChannel`, of each channel. ImageMagick's `-equalize`.
    pub fn equalize(
        &self, #[wasm_bindgen(js_name = "perChannel")] per_channel: Option<bool>,
    ) -> Result<Zune, JsError> {
        self.operation(Equalize::new().per_channel(per_channel.unwrap_or(false)))
    }

    /// Zune operation: transform the colors with a matrix of 4 rows (red,
    /// green, blue and alpha out) and 5 columns (red, green, blue, alpha in and
    /// an offset), on samples from 0 to 1
    #[wasm_bindgen(js_name = colorMatrix)]
    pub fn color_matrix(&self, matrix: ColorMatrixArg) -> Result<Zune, JsError> {
        let invalid = || err("Expected 4 rows of 5 numbers for colorMatrix");
        let matrix: JsValue = matrix.into();
        let rows: Vec<Vec<f32>> =
            serde_wasm_bindgen::from_value(matrix).map_err(|_| invalid())?;
        let rows: Vec<[f32; 5]> = rows
            .iter()
            .map(|row| <[f32; 5]>::try_from(&row[..]))
            .collect::<Result<_, _>>()
            .map_err(|_| invalid())?;
        self.operation(ColorMatrix::new(rows.try_into().map_err(|_| invalid())?))
    }

    /// Zune operation: convert between gamma-encoded samples and linear light
    #[wasm_bindgen(js_name = transferCurve)]
    pub fn transfer_curve(
        &self, function: TransferArg, direction: TransferDirectionArg,
    ) -> Result<Zune, JsError> {
        let function = one_of(
            &text(function, "function")?,
            "function",
            &[
                ("srgb", TransferFunction::Srgb),
                ("rec709", TransferFunction::Rec709),
                ("gamma22", TransferFunction::Gamma2p2),
                ("gamma28", TransferFunction::Gamma2p8),
                ("smpte428", TransferFunction::Smpte428),
                ("log100", TransferFunction::Log100),
                ("log100sqrt10", TransferFunction::Log100Sqrt10),
                ("bt1361", TransferFunction::Bt1361),
                ("smpte240", TransferFunction::Smpte240),
                ("iec61966", TransferFunction::Iec61966),
                ("linear", TransferFunction::Linear),
                ("pq", TransferFunction::PQ),
                ("hlg", TransferFunction::HLG),
            ],
        )?;
        let direction = one_of(
            &text(direction, "direction")?,
            "direction",
            &[
                ("toLinear", ConversionType::GammaToLinear),
                ("toGamma", ConversionType::LinearToGamma),
            ],
        )?;
        self.operation(TransferCurve::new(function, direction))
    }

    /// Zune operation: convert from the embedded ICC profile (sRGB if there is
    /// none) to a built-in one, which is embedded in the output
    #[wasm_bindgen(js_name = colorTransform)]
    pub fn color_transform(&self, profile: ProfileArg) -> Result<Zune, JsError> {
        let profile = one_of(
            &text(profile, "profile")?,
            "profile",
            &[
                ("srgb", ColorProfiles::sRGB),
                ("adobe-rgb", ColorProfiles::AdobeRgb),
                ("display-p3", ColorProfiles::DisplayP3),
                ("display-p3-pq", ColorProfiles::DisplayP3PQ),
                ("bt2020", ColorProfiles::Bt2020),
                ("dci-p3", ColorProfiles::DciP3),
                ("acescg", ColorProfiles::ACEScgLinear),
                ("lab", ColorProfiles::LAB),
            ],
        )?;
        self.keep_metadata().operation(ColorTransform::new(profile))
    }

    /// Zune operation: convert from the embedded ICC profile (sRGB if there is
    /// none) to the one given, which is embedded in the output
    #[wasm_bindgen(js_name = iccTransform)]
    pub fn icc_transform(&self, icc: BytesArg) -> Result<Zune, JsError> {
        let icc = bytes_of(&icc.into()).ok_or_else(|| err("Expected the bytes of a profile"))?;
        let transform = IccTransform::new(icc).map_err(image_err)?;
        self.keep_metadata().operation(transform)
    }

    /// Zune operation: a math expression for every sample, such as
    /// `"val * 0.5"` or `"r: r * 1.5"`, on samples from 0 to 1
    pub fn fx(&self, expression: String) -> Result<Zune, JsError> {
        self.operation(Fx::new(expression))
    }

    /// Zune operation: recolor with a Hald color lookup table image
    #[wasm_bindgen(js_name = haldClut)]
    pub fn hald_clut(&self, clut: ImageArg) -> Result<Zune, JsError> {
        let clut = read_overlay(&clut.into(), None, false)?;
        self.step(move |image| {
            let mut stack = vec![image.clone(), clut.clone()];
            HaldClut::new().execute_multiple(&mut stack)?;
            *image = stack.swap_remove(0);
            Ok(())
        })
    }

    // ------------------------------------------------- filters and geometry

    /// Zune operation: smooth but keep edges. `sigmaColor` is how different
    /// colors can be and still mix, `sigmaSpace` how far apart; a `diameter` of
    /// 0 is worked out from `sigmaSpace`. For 8 and 16-bit images.
    pub fn bilateral(
        &self, diameter: f64, #[wasm_bindgen(js_name = "sigmaColor")] sigma_color: f64,
        #[wasm_bindgen(js_name = "sigmaSpace")] sigma_space: f64,
    ) -> Result<Zune, JsError> {
        let d = non_negative_integer(diameter, "diameter")?;
        self.operation(BilateralFilter::new(
            d.min(10_000) as i32,
            sigma_color as f32,
            sigma_space as f32,
        ))
    }

    /// Zune operation: blur with the average of a `2 * radius + 1` square
    #[wasm_bindgen(js_name = boxBlur)]
    pub fn box_blur(&self, radius: f64) -> Result<Zune, JsError> {
        self.operation(BoxBlur::new(positive_integer(radius, "radius")?))
    }

    /// Zune operation: Sobel edge detection
    pub fn sobel(&self) -> Result<Zune, JsError> {
        self.operation(Sobel::new())
    }

    /// Zune operation: Scharr edge detection
    pub fn scharr(&self) -> Result<Zune, JsError> {
        self.operation(Scharr::new())
    }

    /// Zune operation: find edges in a `2 * ceil(radius) + 1` window (default
    /// radius 1). ImageMagick's `-edge`.
    pub fn edge(&self, radius: Option<f64>) -> Result<Zune, JsError> {
        let radius = in_range(radius.unwrap_or(1.0), 0.0, 127.0, "radius")?;
        self.operation(Edge::new(f64::from(radius)))
    }

    /// Zune operation: make the image look raised (defaults: radius 1,
    /// sigma 1). ImageMagick's `-emboss`.
    pub fn emboss(&self, radius: Option<f64>, sigma: Option<f64>) -> Result<Zune, JsError> {
        let radius = in_range(radius.unwrap_or(1.0), 0.0, 127.0, "radius")?;
        let sigma = in_range(sigma.unwrap_or(1.0), 0.0, 1000.0, "sigma")?;
        self.operation(Emboss::new(f64::from(radius), f64::from(sigma)))
    }

    /// Zune operation: reduce speckle noise and keep edges. ImageMagick's
    /// `-despeckle`.
    pub fn despeckle(&self) -> Result<Zune, JsError> {
        self.operation(Despeckle::new())
    }

    /// Zune operation: smooth flat areas and keep edges, comparing the
    /// brightness of whole pixels in a `width` x `height` window (`height`
    /// defaults to `width`). `intensitySigma` is in 8-bit levels and defaults
    /// to the window's diagonal; `spatialSigma` is in pixels and defaults to a
    /// quarter of it. ImageMagick's `-bilateral-blur`.
    #[wasm_bindgen(js_name = bilateralBlur)]
    pub fn bilateral_blur(
        &self, width: f64, height: Option<f64>,
        #[wasm_bindgen(js_name = "intensitySigma")] intensity_sigma: Option<f64>,
        #[wasm_bindgen(js_name = "spatialSigma")] spatial_sigma: Option<f64>,
    ) -> Result<Zune, JsError> {
        let width = positive_integer(width, "width")?;
        let height = match height {
            Some(h) => positive_integer(h, "height")?,
            None => width,
        };
        let diagonal = ((width * width + height * height) as f64).sqrt();
        let intensity = in_range(intensity_sigma.unwrap_or(diagonal), 0.0, 1e6, "intensitySigma")?;
        let spatial = in_range(spatial_sigma.unwrap_or(0.25 * diagonal), 0.0, 1e6, "spatialSigma")?;
        self.operation(
            BilateralBlur::new(width, height).with_sigmas(f64::from(intensity), f64::from(spatial)),
        )
    }

    /// Zune operation: move the image `x` pixels right and `y` down (negative
    /// for left and up), wrapping around. ImageMagick's `-roll`.
    pub fn roll(&self, x: f64, y: f64) -> Result<Zune, JsError> {
        let whole = |v: f64, name: &str| {
            if v.fract() == 0.0 && v.abs() <= 1e15 {
                Ok(v as i64)
            } else {
                Err(err(format!("Expected an integer for {name} but received {v}")))
            }
        };
        self.operation(Roll::new(whole(x, "x")?, whole(y, "y")?))
    }

    /// Zune operation: insert `width` columns at `left` and `height` rows at
    /// `top`, of `background` (default white). ImageMagick's `-splice`.
    pub fn splice(
        &self, width: f64, height: f64, left: f64, top: f64, background: Option<ColorArg>,
    ) -> Result<Zune, JsError> {
        let color = match background {
            None => Rgba::WHITE,
            Some(c) => serde_wasm_bindgen::from_value(c.into())
                .map_err(|e| err(format!("Invalid background: {e}")))?,
        };
        let splice = Splice::new(
            non_negative_integer(width, "width")?,
            non_negative_integer(height, "height")?,
            non_negative_integer(left, "left")?,
            non_negative_integer(top, "top")?,
        )
        .with_color(color.0);
        self.operation(splice)
    }

    /// Zune operation: remove `width` columns from `left` and `height` rows
    /// from `top`. ImageMagick's `-chop`.
    pub fn chop(&self, width: f64, height: f64, left: f64, top: f64) -> Result<Zune, JsError> {
        self.operation(Chop::new(
            non_negative_integer(width, "width")?,
            non_negative_integer(height, "height")?,
            non_negative_integer(left, "left")?,
            non_negative_integer(top, "top")?,
        ))
    }

    /// Zune operation: replace each pixel with a statistic of the
    /// `2 * radius + 1` square around it. For 8 and 16-bit images.
    pub fn spatial(&self, radius: f64, operation: SpatialArg) -> Result<Zune, JsError> {
        let operation = one_of(
            &text(operation, "operation")?,
            "operation",
            &[
                ("contrast", SpatialOperations::Contrast),
                ("maximum", SpatialOperations::Maximum),
                ("gradient", SpatialOperations::Gradient),
                ("minimum", SpatialOperations::Minimum),
                ("mean", SpatialOperations::Mean),
            ],
        )?;
        self.operation(SpatialOps::new(positive_integer(radius, "radius")?, operation))
    }

    /// Zune operation: keep one half of the image and reflect it onto the other
    pub fn mirror(&self, keep: MirrorArg) -> Result<Zune, JsError> {
        self.operation(Mirror::new(one_of(
            &text(keep, "keep")?,
            "keep",
            &[
                ("top", MirrorMode::North),
                ("bottom", MirrorMode::South),
                ("right", MirrorMode::East),
                ("left", MirrorMode::West),
            ],
        )?))
    }

    /// Zune operation: swap rows and columns
    pub fn transpose(&self) -> Result<Zune, JsError> {
        self.operation(Transpose::new())
    }

    // --------------------------------------------------------------- channel

    /// Zune operation: multiply the colors by alpha
    #[wasm_bindgen(js_name = premultiplyAlpha)]
    pub fn premultiply_alpha(&self) -> Result<Zune, JsError> {
        self.operation(PremultiplyAlpha::new(AlphaState::PreMultiplied))
    }

    /// Zune operation: divide the colors by alpha
    #[wasm_bindgen(js_name = unpremultiplyAlpha)]
    pub fn unpremultiply_alpha(&self) -> Result<Zune, JsError> {
        self.operation(PremultiplyAlpha::new(AlphaState::NonPreMultiplied))
    }

    /// Limit the zune operations called after this to some channels: letters
    /// (`"R"`, `"GB"`, `"RGBA"`), names (`"red"`, `"alpha"`) or numbers
    /// (`"0,2"`). `null` selects all again.
    #[wasm_bindgen(js_name = channelMask)]
    pub fn channel_mask(&self, channels: Option<String>) -> Result<Zune, JsError> {
        let mask = match channels {
            None => ChannelMask::ALL,
            Some(channels) => ChannelMask::parse(&channels).map_err(err)?,
        };
        self.step(move |image| {
            image.set_channel_mask(mask);
            Ok(())
        })
    }

    // -------------------------------------------------------- several images

    /// Zune operation: mix in another image of the same size, `alpha` (0 to 1)
    /// of it
    pub fn blend(&self, image: ImageArg, alpha: f64) -> Result<Zune, JsError> {
        let source = read_overlay(&image.into(), None, false)?;
        let blend = Blend::new(in_range(alpha, 0.0, 1.0, "alpha")?);
        self.step(move |image| blend.blend(&matching(&source, image)?, image))
    }

    /// Zune operation: join images to the right of this one, or below it with
    /// `"vertical"`
    pub fn append(
        &self, images: ImagesArg, direction: Option<DirectionArg>,
    ) -> Result<Zune, JsError> {
        let images = read_images(images)?;
        let direction = if direction_is_horizontal(direction)? {
            AppendDirection::Horizontal
        } else {
            AppendDirection::Vertical
        };
        self.step(move |image| run_stack(image, &images, &Append::new(direction)))
    }

    /// Zune operation: like `append`, with `offset` pixels between the images,
    /// or overlapping them if it is negative
    pub fn smush(
        &self, images: ImagesArg, direction: Option<DirectionArg>, offset: Option<i32>,
    ) -> Result<Zune, JsError> {
        let images = read_images(images)?;
        let direction = if direction_is_horizontal(direction)? {
            SmushDirection::Horizontal
        } else {
            SmushDirection::Vertical
        };
        let offset = offset.unwrap_or(0);
        self.step(move |image| run_stack(image, &images, &Smush::new(direction, offset)))
    }

    /// Run the pipeline and measure how similar the result is to another image
    /// of the same size, with the structural similarity index: 1 if they are
    /// identical
    #[wasm_bindgen(unchecked_return_type = "Promise<number>")]
    pub fn ssim(&self, image: ImageArg) -> Promise {
        promise((|| {
            let other = read_overlay(&image.into(), None, false)?;
            let result = self.process().map_err(image_err)?.0;
            let other = matching(&other, &result).map_err(image_err)?;
            let (_, mean) = zune_imageprocs::ssim::ssim(&other, &result).map_err(image_err)?;
            Ok(f64::from(mean).into())
        })())
    }

    // ---------------------------------------------------------------- output

    /// Set the depth of the output: `uchar` (the default), `ushort` or
    /// `float`. Formats that cannot store it get the closest they can.
    #[wasm_bindgen(js_name = toDepth)]
    pub fn to_depth(&self, depth: DepthArg) -> Result<Zune, JsError> {
        let depth = parse_depth(&text(depth, "depth")?)?;
        Ok(self.with(|s| s.baton.depth = Some(depth)))
    }

    /// Embed an ICC profile in the output, without converting any pixels (see
    /// `iccTransform`). Other metadata is kept too.
    #[wasm_bindgen(js_name = withIccProfile)]
    pub fn with_icc_profile(&self, icc: BytesArg) -> Result<Zune, JsError> {
        let icc = bytes_of(&icc.into()).ok_or_else(|| err("Expected the bytes of a profile"))?;
        Ok(self.keep_metadata().with(|s| s.output.icc = Some(Rc::new(icc))))
    }
}

/// Create a pipeline from the average of several images of the same size, e.g.
/// to reduce the noise of several exposures
#[wasm_bindgen]
pub fn average(images: ImagesArg) -> Result<Zune, JsError> {
    let images = read_images(images)?;
    let Some(first) = images.first() else {
        return Err(err("average needs at least one image"));
    };
    let mut stack = images
        .iter()
        .map(|image| matching(image, first))
        .collect::<Result<Vec<_>, _>>()
        .map_err(image_err)?;
    AverageSequence::new().execute_multiple(&mut stack).map_err(image_err)?;
    let image = stack.pop().ok_or_else(|| err("average left no image"))?;
    Zune::from_image(image)
}

/// Create a pipeline from the frames of an animation, which are images of the
/// same size
#[wasm_bindgen(js_name = fromFrames)]
pub fn from_frames(images: ImagesArg, options: Option<AnimationArg>) -> Result<Zune, JsError> {
    let options: options::AnimationOptions =
        options::parse(&optional(options), "animation options")?;
    let mut images = read_images(images)?.into_iter();
    let mut animation = images.next().ok_or_else(|| err("fromFrames needs at least one image"))?;
    for image in images {
        if image.dimensions() != animation.dimensions() {
            return Err(err("The frames of an animation must have the same size"));
        }
        let frame = matching(&image, &animation).map_err(image_err)?.frames_ref()[0].clone();
        animation.push_frame(frame).map_err(image_err)?;
    }
    set_delays(&mut animation, &options.delay.unwrap_or(Delay::All(100.0))).map_err(image_err)?;
    let loops = options.loop_count.unwrap_or(0.0).max(0.0) as u32;
    animation.metadata_mut().set_loop_count(Some(loops));
    Zune::from_image(animation)
}
