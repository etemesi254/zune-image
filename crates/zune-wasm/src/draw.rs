/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Drawing, from zune_imageprocs::draw: ImageMagick's drawing language (MVG), text, and
//! images made from a drawing.
//!
//! There are no font files or installed fonts in WebAssembly, so text uses the fonts
//! given to [`add_font`]. Drawing is one of zune's own operations: it runs in the order it
//! is called, after sharp's steps.

use std::sync::Arc;

use serde::Deserialize;
use wasm_bindgen::prelude::*;
use zune_image::image::Image;
use zune_imageprocs::composite::Gravity as ZGravity;
use zune_imageprocs::draw::fonts::{self, FontNames, FontSpec};
use zune_imageprocs::draw::mvg::Mvg;
use zune_imageprocs::draw::text::{Align, DrawText, Font, TextStyle};
use zune_imageprocs::draw::Style;

use crate::api::{bytes_of, err, image_err, Zune};
use crate::color::Rgba;
use crate::geometry::Gravity;
use crate::ops::gravity;
use crate::options;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(typescript_type = "Uint8Array | ArrayBuffer")]
    pub type FontBytesArg;
    #[wasm_bindgen(typescript_type = "TextOptions")]
    pub type TextOptionsArg;
    #[wasm_bindgen(typescript_type = "DrawingOptions")]
    pub type DrawingOptionsArg;
    #[wasm_bindgen(typescript_type = "FontInfo")]
    pub type FontInfoResult;
    #[wasm_bindgen(typescript_type = "FontInfo[]")]
    pub type FontInfoList;
}

#[wasm_bindgen(typescript_custom_section)]
const TS_DRAW: &'static str = r##"
/** What a font added with `addFont` is called, which `font` in `text()` and in drawings can name. */
export interface FontInfo {
  /** Such as `"DejaVu Sans"`. Text in this family can also be asked for by weight and style. */
  family: string;
  /** Such as `"DejaVu Sans Bold"`. */
  fullName: string;
  /** Such as `"DejaVuSans-Bold"`. */
  postscriptName: string;
  /** 100 to 900, 400 is normal. */
  weight: number;
  style: "normal" | "italic" | "oblique";
}

export interface TextOptions {
  /** Pixels from the left; with `gravity`, from that side. Default 0. */
  left?: number;
  /**
   * Pixels from the top to the baseline of the first line; with `gravity`, from that side to
   * the edge of the text. Default 0.
   */
  top?: number;
  /** The side or corner `left` and `top` are measured from. */
  gravity?: Gravity;
  /** Where lines start: they `"left"`, are centered on (`"center"`) or end at (`"right"`) the position. */
  align?: "left" | "center" | "centre" | "right";
  /**
   * A font added with `addFont`: its full name, PostScript name or family. Without one,
   * the added font closest to a regular one.
   */
  font?: string;
  /** 100 to 900, or `"normal"` or `"bold"`, among the fonts of the `font` family. */
  weight?: number | "normal" | "bold";
  /** Among the fonts of the `font` family. */
  style?: "normal" | "italic" | "oblique";
  /** Height of the letters in pixels. Default 16. */
  size?: number;
  /** Default black. */
  fill?: Color;
  /** An outline around the letters. */
  stroke?: Color;
  /** Width of the outline in pixels. Default 1. */
  strokeWidth?: number;
  /** A color behind the text. */
  background?: Color;
  /** Extra pixels between letters. */
  letterSpacing?: number;
  /** Extra pixels between lines. */
  lineSpacing?: number;
}

export interface DrawingOptions {
  /** Width of the image; without it, the drawing's `viewbox`. */
  width?: number;
  /** Height of the image; without it, the drawing's `viewbox`. */
  height?: number;
  /** What the image is filled with before drawing. Default transparent. */
  background?: Color;
  /** How much larger to make the image and everything in it. Default 1. */
  scale?: number;
}
"##;

/// JavaScript's view of a font's names
fn font_info(names: &FontNames) -> Result<JsValue, JsError> {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "camelCase")]
    struct Info<'a> {
        family: &'a str,
        full_name: &'a str,
        postscript_name: &'a str,
        weight: u16,
        style: &'static str,
    }
    let style = match (names.italic, names.oblique) {
        (true, _) => "italic",
        (_, true) => "oblique",
        _ => "normal",
    };
    let info = Info {
        family: &names.family,
        full_name: &names.full_name,
        postscript_name: &names.postscript_name,
        weight: names.weight,
        style,
    };
    serde_wasm_bindgen::to_value(&info).map_err(|e| err(e.to_string()))
}

/// Add a TrueType or OpenType font for text to use, and return what it is called.
/// `index` picks a font of a collection (`.ttc`). Fonts stay added until `clearFonts`, for
/// every pipeline.
#[wasm_bindgen(js_name = addFont)]
pub fn add_font(font: FontBytesArg, index: Option<u32>) -> Result<FontInfoResult, JsError> {
    let bytes = bytes_of(&font.into()).ok_or_else(|| err("Expected the bytes of a font"))?;
    let font = Font::new(bytes, index.unwrap_or(0)).map_err(image_err)?;
    Ok(font_info(&fonts::add(font))?.unchecked_into())
}

/// The fonts added with `addFont`
#[wasm_bindgen]
pub fn fonts() -> Result<FontInfoList, JsError> {
    let list = js_sys::Array::new();
    for names in fonts::added() {
        list.push(&font_info(&names)?);
    }
    Ok(list.unchecked_into())
}

/// Remove the fonts added with `addFont`
#[wasm_bindgen(js_name = clearFonts)]
pub fn clear_fonts() {
    fonts::clear();
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TextOptions {
    left: Option<f64>,
    top: Option<f64>,
    gravity: Option<String>,
    align: Option<String>,
    font: Option<String>,
    weight: Option<WeightArg>,
    style: Option<String>,
    size: Option<f64>,
    fill: Option<Rgba>,
    stroke: Option<Rgba>,
    stroke_width: Option<f64>,
    background: Option<Rgba>,
    letter_spacing: Option<f64>,
    line_spacing: Option<f64>,
}

/// A font weight: a number, or a word for one
#[derive(Deserialize)]
#[serde(untagged)]
enum WeightArg {
    Number(f64),
    Word(String),
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct DrawingOptions {
    width: Option<f64>,
    height: Option<f64>,
    background: Option<Rgba>,
    scale: Option<f64>,
}

fn finite(value: Option<f64>, default: f64, name: &str) -> Result<f64, String> {
    match value {
        None => Ok(default),
        Some(v) if v.is_finite() => Ok(v),
        Some(v) => Err(format!("Expected a finite number for {name} but received {v}")),
    }
}

/// The text operation that `options` describe
fn text_operation(text: String, o: TextOptions) -> Result<DrawText, String> {
    let size = finite(o.size, 16.0, "size")?;
    if size <= 0.0 {
        return Err(format!("Expected a positive size but received {size}"));
    }
    let weight = match &o.weight {
        None => 0,
        Some(WeightArg::Number(w)) if (1.0..=1000.0).contains(w) => *w as u16,
        Some(WeightArg::Word(w)) if w == "normal" => 400,
        Some(WeightArg::Word(w)) if w == "bold" => 700,
        Some(_) => return Err("Expected weight to be 100 to 900, \"normal\" or \"bold\"".into()),
    };
    let (italic, oblique) = match o.style.as_deref() {
        None | Some("normal") => (false, false),
        Some("italic") => (true, false),
        Some("oblique") => (false, true),
        Some(other) => {
            return Err(format!(
                "Expected style to be one of normal, italic, oblique but received {other:?}"
            ))
        }
    };
    // a name finds that font; with a weight or style it is a family to pick from
    let find = if o.weight.is_none() && o.style.is_none() {
        FontSpec { name: o.font, ..FontSpec::default() }
    } else {
        FontSpec { family: o.font, weight, italic, oblique, ..FontSpec::default() }
    };
    let gravity = match o.gravity.as_deref() {
        None => None,
        Some(name) => Some(match gravity(name)? {
            Gravity::Centre => ZGravity::Center,
            Gravity::North => ZGravity::Top,
            Gravity::NorthEast => ZGravity::TopRight,
            Gravity::East => ZGravity::Right,
            Gravity::SouthEast => ZGravity::BottomRight,
            Gravity::South => ZGravity::Bottom,
            Gravity::SouthWest => ZGravity::BottomLeft,
            Gravity::West => ZGravity::Left,
            Gravity::NorthWest => ZGravity::TopLeft,
        }),
    };
    let align = match o.align.as_deref() {
        None => None,
        Some("left") => Some(Align::Left),
        Some("center" | "centre") => Some(Align::Center),
        Some("right") => Some(Align::Right),
        Some(other) => {
            return Err(format!(
                "Expected align to be one of left, center, right but received {other:?}"
            ))
        }
    };
    // the font is looked for now, so that a missing one is an error here
    let look = TextStyle {
        find,
        size,
        gravity,
        align,
        background: o.background.map_or([0.0; 4], |c| c.0),
        letter_spacing: finite(o.letter_spacing, 0.0, "letterSpacing")?,
        line_spacing: finite(o.line_spacing, 0.0, "lineSpacing")?,
        ..TextStyle::default()
    };
    let font: Arc<Font> = look.find_font().map_err(|e| e.to_string())?;
    let look = TextStyle { font: Some(font), ..look };
    let style = Style {
        stroke: o.stroke.map_or([0.0; 4], |c| c.0).into(),
        stroke_width: finite(o.stroke_width, 1.0, "strokeWidth")?,
        ..Style::filled(o.fill.map_or([0.0, 0.0, 0.0, 1.0], |c| c.0))
    };
    let position = (finite(o.left, 0.0, "left")?, finite(o.top, 0.0, "top")?);
    Ok(DrawText::new(text, position, look).with_style(style))
}

#[wasm_bindgen]
impl Zune {
    /// Zune operation: draw with ImageMagick's drawing language (MVG), as in
    /// `magick -draw`, such as `"fill red circle 50,50 50,10"` or
    /// `"font-size 24 text 10,30 'Hello'"`. Text uses the fonts given to `addFont`; the
    /// `image` primitive is not supported.
    pub fn draw(&self, drawing: String) -> Result<Zune, JsError> {
        self.operation(Mvg::new(drawing))
    }

    /// Zune operation: write text, in a font given to `addFont`. Lines are split at `\n`.
    pub fn text(&self, text: String, options: Option<TextOptionsArg>) -> Result<Zune, JsError> {
        let options: JsValue = options.map_or(JsValue::UNDEFINED, Into::into);
        let o: TextOptions = options::parse(&options, "text options")?;
        self.operation(text_operation(text, o).map_err(err)?)
    }
}

/// A pipeline that starts from a drawing in ImageMagick's language. The size is `width`
/// and `height`, or the drawing's `viewbox`; the image is 8-bit RGBA, or RGB when the
/// background is opaque.
#[wasm_bindgen(js_name = fromDrawing)]
pub fn from_drawing(drawing: String, options: Option<DrawingOptionsArg>) -> Result<Zune, JsError> {
    let options: JsValue = options.map_or(JsValue::UNDEFINED, Into::into);
    let o: DrawingOptions = options::parse(&options, "drawing options")?;
    Zune::from_image(render(drawing, o).map_err(err)?)
}

/// The image of `fromDrawing`
fn render(drawing: String, o: DrawingOptions) -> Result<Image, String> {
    let side = |v: Option<f64>, name: &str| -> Result<Option<usize>, String> {
        match v {
            None => Ok(None),
            Some(v) if v.fract() == 0.0 && (1.0..=16384.0).contains(&v) => Ok(Some(v as usize)),
            Some(v) => Err(format!("Expected an integer from 1 to 16384 for {name} but received {v}")),
        }
    };
    let size = match (side(o.width, "width")?, side(o.height, "height")?) {
        (Some(w), Some(h)) => Some((w, h)),
        (None, None) => None,
        _ => return Err("Expected both width and height, or neither".into()),
    };
    let scale = finite(o.scale, 1.0, "scale")?;
    if !(scale > 0.0 && scale <= 64.0) {
        return Err(format!("Expected a scale above 0 and at most 64 but received {scale}"));
    }
    let background = o.background.map_or([0.0; 4], |c| c.0);
    Mvg::new(drawing)
        .render(size, scale, background)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use zune_core::colorspace::ColorSpace;
    use zune_image::traits::OperationsTrait;

    use super::*;

    fn dejavu(name: &str) -> Option<Font> {
        let bytes = std::fs::read(format!("/usr/share/fonts/truetype/dejavu/{name}")).ok()?;
        Font::new(bytes, 0).ok()
    }

    /// Columns and rows, first and last
    type Extent = ((usize, usize), (usize, usize));

    /// The columns and rows with dark pixels, in a white RGB image
    fn ink(image: &Image) -> Option<Extent> {
        let (w, h) = image.dimensions();
        let pixels = &image.flatten_to_u8()[0];
        let dark: Vec<(usize, usize)> = (0..w * h)
            .filter(|i| pixels[i * 3] < 128)
            .map(|i| (i % w, i / w))
            .collect();
        let xs = dark.iter().map(|p| p.0);
        let ys = dark.iter().map(|p| p.1);
        Some(((xs.clone().min()?, xs.max()?), (ys.clone().min()?, ys.max()?)))
    }

    fn write(text: &str, o: TextOptions) -> Result<Option<Extent>, String> {
        let mut image = Image::fill(255_u8, ColorSpace::RGB, 200, 100);
        text_operation(text.to_string(), o)?
            .execute(&mut image)
            .map_err(|e| e.to_string())?;
        Ok(ink(&image))
    }

    #[test]
    fn text_and_drawings() {
        let (Some(regular), Some(bold)) = (dejavu("DejaVuSans.ttf"), dejavu("DejaVuSans-Bold.ttf"))
        else {
            eprintln!("skipping: DejaVu Sans is not installed");
            return;
        };
        fonts::clear();
        // With zune-imageprocs' `system-fonts` feature, text falls back to installed fonts
        // when none were added. WebAssembly builds don't have it, but a workspace build
        // does, because zune-bin turns it on and cargo unifies the features. So the errors
        // for a missing font are only checked where no installed font is found.
        let installed = fonts::find(&fonts::FontSpec::default()).is_ok();
        if !installed {
            assert!(write("Hi", TextOptions::default()).is_err(), "no font added");
        }
        fonts::add(bold);
        fonts::add(regular);

        // without gravity, top is the baseline
        let options = || TextOptions { left: Some(10.0), top: Some(50.0), size: Some(30.0), ..TextOptions::default() };
        let ((x0, _), (y0, y1)) = write("Hi", options()).unwrap().unwrap();
        assert!((9..=13).contains(&x0) && y1 <= 51 && y0 > 20, "{x0} {y0} {y1}");

        // with gravity, the offset is from that corner to the text
        let corner = TextOptions { gravity: Some("southeast".into()), ..options() };
        let ((_, x1), (_, y1)) = write("Hi", corner).unwrap().unwrap();
        assert!(x1 < 190 && x1 > 170 && y1 < 50 && y1 > 35, "{x1} {y1}");

        // the regular and bold fonts differ in how much they cover
        let width = |o: TextOptions| write("Hi", o).unwrap().map(|((a, b), _)| b - a).unwrap();
        let bold = width(TextOptions { font: Some("DejaVu Sans Bold".into()), ..options() });
        let family_bold = width(TextOptions { font: Some("DejaVu Sans".into()), weight: Some(WeightArg::Word("bold".into())), ..options() });
        let regular = width(options());
        assert_eq!(bold, family_bold);
        assert!(bold > regular, "{bold} {regular}");

        if !installed {
            let missing = write("Hi", TextOptions { font: Some("Helvetica".into()), ..options() });
            assert!(missing.unwrap_err().contains("DejaVu Sans Bold"));
        }
        assert!(write("Hi", TextOptions { align: Some("middle".into()), ..options() }).is_err());
        assert!(write("Hi", TextOptions { size: Some(-1.0), ..options() }).is_err());

        // a drawing, and text in it with an added font
        let image = render(
            "viewbox 0 0 64 32\nfill black circle 16,16 16,4\nfont-size 20 text 34,24 'A'".into(),
            DrawingOptions { background: Some(Rgba([1.0; 4])), ..DrawingOptions::default() },
        )
        .unwrap();
        assert_eq!(image.dimensions(), (64, 32));
        let ((x0, x1), _) = ink(&image).unwrap();
        assert!(x0 <= 5 && x1 >= 40, "{x0} {x1}");
        let scaled = render(
            "viewbox 0 0 64 32".into(),
            DrawingOptions { scale: Some(2.0), ..DrawingOptions::default() },
        )
        .unwrap();
        assert_eq!((scaled.dimensions(), scaled.colorspace()), ((128, 64), ColorSpace::RGBA));
        assert!(render("fill red point 1,1".into(), DrawingOptions::default()).is_err(), "no size");
        fonts::clear();
    }
}
