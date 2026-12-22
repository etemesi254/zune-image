/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! ImageMagick's drawing language (MVG), as `-draw` takes it: [`Mvg`] draws a string.
//!
//! The string is run from left to right. Settings such as `fill red` change how things are
//! drawn, primitives such as `line 0,0 9,9` draw. `push graphic-context` and
//! `pop graphic-context` save and restore the settings.
//!
//! It has shapes, SVG paths, text, transformations, clip paths, masks, patterns, gradients
//! and named definitions. See ImageMagick's
//! [documentation](https://imagemagick.org/./zscript/magick-vector-graphics.php).
//!
//! # Differences from ImageMagick
//! - A drawing can't load images, so `image` is an error. Draw them with
//!   [`Composite`](crate::composite::Composite).
//! - Edges are smoothed by area, ImageMagick does it by the distance to the shape.
//! - `fill` and `stroke` replace a pattern, which stays in ImageMagick.
//! - `opacity` doesn't make an outline visible that has no color.
//! - Radial gradients use their radius.
//! - Unknown keywords and fonts are errors.
//! - Text has the limits in [`text`](super::text).
//!
//! # Example
//! ```
//! use zune_core::colorspace::ColorSpace;
//! use zune_image::image::Image;
//! use zune_image::traits::OperationsTrait;
//! use zune_imageprocs::draw::mvg::Mvg;
//!
//! let mut image = Image::fill(255_u8, ColorSpace::RGB, 128, 128);
//! let drawing = "
//!     fill tomato stroke black stroke-width 2
//!     translate 64,64 rotate 15
//!     roundrectangle -40,-25 40,25 8,8
//! ";
//! Mvg::new(drawing).execute(&mut image).unwrap();
//! ```

mod tokens;

use alloc::collections::BTreeMap;

use tiny_skia::{FillRule, LineCap, LineJoin, PathBuilder, Rect};
use zune_core::bit_depth::BitType;
use zune_core::colorspace::ColorSpace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::OperationsTrait;

use self::tokens::Tokens;
use super::color::{parse_color, Rgba};
use super::draw_shape;
use super::flood_fill::{paint_pixels, Method, Select};
use super::fonts::FontSpec;
use super::render::{check_style, fill_path, gradient, on_rgba, Fill, Res, Stop, COLORSPACES};
use super::shape::{limited, svg_path, Shape};
use super::style::{Affine, Clip, Paint, Style};
use super::text::{draw_text, Align, Decoration, Spacing, TextStyle};
use crate::composite::Gravity;
use crate::prelude::*;

/// How deep definitions can use each other
const MAX_DEPTH: usize = 32;
/// How many times definitions can be used in one string, so that a few lines that use
/// each other can't take forever
const MAX_USES: usize = 20_000;

/// The largest width and height a drawing can ask for, the same as the decoders allow
const MAX_SIZE: usize = 1 << 14;

/// What a drawing starts with
#[derive(Clone, Debug)]
pub struct Settings {
    /// For shapes, and the colors of text
    pub style: Style,
    /// For text
    pub text: TextStyle,
    /// The color `filltoborder` stops at
    pub border: Rgba,
    /// How different colors can be and still match in `color` and `alpha`, from 0 to 1
    pub fuzz: f32,
}

impl Default for Settings {
    fn default() -> Settings {
        let gray = 223.0 / 255.0;
        Settings {
            style: Style::default(),
            text: TextStyle::default(),
            border: [gray, gray, gray, 1.0],
            fuzz: 0.0,
        }
    }
}

impl Settings {
    /// Change a setting by its keyword in the language, such as `stroke-width` to `2`. The
    /// value is used as it is, it needs no quotes.
    ///
    /// # Errors
    /// If there is no such setting, or the value is not valid
    ///
    /// # Example
    /// ```
    /// use zune_imageprocs::draw::mvg::Settings;
    ///
    /// let mut settings = Settings::default();
    /// settings.set("stroke-width", "2").unwrap();
    /// settings.set("font-weight", "bold").unwrap();
    /// assert_eq!(settings.style.stroke_width, 2.0);
    /// assert!(settings.set("stroke-width", "wide").is_err());
    /// ```
    pub fn set(&mut self, keyword: &str, value: &str) -> Result<(), ImageErrors> {
        match keyword {
            "fill" => self.style.fill = parse_color(value)?.into(),
            "stroke" => self.style.stroke = parse_color(value)?.into(),
            _ => {
                let mut context = Context::new(self);
                if !setting(keyword, &mut Tokens::single(value), &mut context)? {
                    return Err(format!("unrecognized drawing setting `{keyword}`").into());
                }
                *self = Settings {
                    style: context.style,
                    text: context.text,
                    border: context.border,
                    fuzz: context.fuzz,
                };
            }
        }
        Ok(())
    }
}

/// Draw a string in ImageMagick's language, see the [module documentation](self).
///
/// An image without alpha gets it if something becomes transparent, and a grayscale image
/// becomes RGB if something is drawn that is not gray.
#[derive(Clone, Debug)]
pub struct Mvg {
    source: String,
    settings: Settings,
}

impl Mvg {
    /// Draw `source`
    #[must_use]
    pub fn new(source: impl Into<String>) -> Mvg {
        Mvg { source: source.into(), settings: Settings::default() }
    }

    /// Set what the drawing starts with
    #[must_use]
    pub fn with_settings(mut self, settings: Settings) -> Mvg {
        self.settings = settings;
        self
    }

    /// The width and height the drawing asks for: the size of the `viewbox x1 y1 x2 y2` on
    /// the first line that starts with one, `None` without it.
    ///
    /// As in ImageMagick a view box only sets the size, it doesn't move the drawing.
    #[must_use]
    pub fn size(&self) -> Option<(f64, f64)> {
        let corners = self.source.lines().find_map(|line| {
            let mut tokens = Tokens::new(line);
            let keyword = tokens.next()?;
            if keyword.quoted || !keyword.text.eq_ignore_ascii_case("viewbox") {
                return None;
            }
            Some((tokens.point().ok()?, tokens.point().ok()?))
        });
        let ((x1, y1), (x2, y2)) = corners?;
        (x2 > x1 && y2 > y1).then_some((x2 - x1, y2 - y1))
    }

    /// Draw on a new image filled with `background` (red, green, blue, alpha from 0 to 1)
    ///
    /// The image has 8 bits per channel. It is RGB, or RGBA if something is transparent.
    ///
    /// # Arguments
    /// * `size`: Width and height, `None` for the [`size`](Self::size) in the drawing
    /// * `scale`: How much larger to make the image and everything in it. 2.0 gives twice the
    ///   width and height.
    ///
    /// # Errors
    /// If neither `size` nor the drawing has a size, if the image would be empty, if the
    /// drawing asks for more than 16384 pixels in a direction, or if it can't be drawn
    ///
    /// # Example
    /// ```
    /// use zune_imageprocs::draw::mvg::Mvg;
    ///
    /// let drawing = Mvg::new("viewbox 0 0 64 48\nfill tomato circle 32,24 32,4");
    /// let image = drawing.render(None, 1.0, [1.0; 4]).unwrap();
    /// assert_eq!(image.dimensions(), (64, 48));
    /// ```
    pub fn render(
        &self, size: Option<(usize, usize)>, scale: f64, background: Rgba,
    ) -> Result<Image, ImageErrors> {
        let (width, height) = match size {
            Some((width, height)) => (width as f64, height as f64),
            None => self
                .size()
                .ok_or("the drawing has no size, give one or start a line with `viewbox`")?,
        };
        // like ImageMagick: a view box is rounded, and scaling leaves no partly covered edge.
        // This also makes 0 of NaN. The small number is for inexact scales.
        let [width, height] =
            [width, height].map(|v| ((v + 0.5) as usize as f64 * scale + 1e-6) as usize);
        if width == 0 || height == 0 {
            return Err(format!("can't draw on an image of {width}x{height}").into());
        }
        if size.is_none() && width.max(height) > MAX_SIZE {
            let error = format!("the drawing is {width}x{height}, the limit is {MAX_SIZE}");
            return Err(error.into());
        }

        let color = background.map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
        let (colorspace, color) = match color {
            [.., 255] => (ColorSpace::RGB, &color[..3]),
            _ => (ColorSpace::RGBA, &color[..]),
        };
        let pixels = width.checked_mul(height).ok_or("the image is too large")?;
        let mut image = Image::from_u8(&color.repeat(pixels), width, height, colorspace);

        let mut drawing = self.clone();
        let transform = &mut drawing.settings.style.transform;
        *transform = Affine::scaling(scale, scale).then(transform);
        drawing.execute(&mut image)?;
        Ok(image)
    }
}

impl OperationsTrait for Mvg {
    fn name(&self) -> &'static str {
        "Draw MVG"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        check_style(image, &self.settings.style)?;
        on_rgba(image, |image| {
            let mut program = Program { macros: BTreeMap::new(), tiles: BTreeMap::new(), uses: 0 };
            program.run(image, &self.source, &Context::new(&self.settings), false, 0)
        })
    }

    fn supported_colorspaces(&self) -> &'static [ColorSpace] {
        COLORSPACES
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }
}

/// The current settings of a running drawing
#[derive(Clone)]
struct Context {
    style: Style,
    text: TextStyle,
    border: Rgba,
    fuzz: f32,
    fill_opacity: f32,
    stroke_opacity: f32,
    /// Opacities multiply, as in SVG, where they normally replace each other
    svg: bool,
    /// False in definitions, which are only drawn when they are used
    visible: bool,
    /// Colors are ignored in clip paths
    clipping: bool,
    /// From `mask`, `style.clip` is from `clip-path`
    mask: Option<Clip>,
}

impl Context {
    fn new(settings: &Settings) -> Context {
        Context {
            style: settings.style.clone(),
            text: settings.text.clone(),
            border: settings.border,
            fuzz: settings.fuzz,
            fill_opacity: 1.0,
            stroke_opacity: 1.0,
            svg: false,
            visible: true,
            clipping: false,
            mask: None,
        }
    }

    /// Clip path and mask together
    fn clip(&self) -> Option<Clip> {
        match (&self.style.clip, &self.mask) {
            (Some(a), Some(b)) => Some(a.and(b)),
            (a, b) => a.clone().or_else(|| b.clone()),
        }
    }

    /// The style with the mask in its clip
    fn final_style(&self) -> Style {
        Style { clip: self.clip(), ..self.style.clone() }
    }

    fn set_opacity(&mut self, opacity: f64, fill: bool, stroke: bool) {
        let opacity = opacity.clamp(0.0, 1.0) as f32;
        for (change, current, paint) in [
            (fill, &mut self.fill_opacity, &mut self.style.fill),
            (stroke, &mut self.stroke_opacity, &mut self.style.stroke),
        ] {
            if change {
                *current = if self.svg { *current * opacity } else { opacity };
                *paint = paint.clone().with_opacity(*current);
            }
        }
    }
}

fn parse_style(font: &mut FontSpec, style: &str) -> Res {
    (font.italic, font.oblique) = match style.to_lowercase().as_str() {
        "normal" | "any" | "undefined" => (false, false),
        "italic" => (true, false),
        "oblique" => (false, true),
        _ => return Err(format!("unrecognized font style `{style}`").into()),
    };
    Ok(())
}

fn parse_weight(current: u16, weight: &str) -> Res<u16> {
    Ok(match weight.to_lowercase().replace(['-', ' '], "").as_str() {
        "all" | "any" | "undefined" | "normal" | "regular" => 400,
        "thin" | "hairline" => 100,
        "extralight" | "ultralight" => 200,
        "light" => 300,
        "medium" => 500,
        "demibold" | "semibold" => 600,
        "bold" => 700,
        "extrabold" | "ultrabold" => 800,
        "heavy" | "black" => 900,
        "bolder" => (current.max(400) + 100).min(900),
        "lighter" => {
            if current == 0 {
                300
            } else {
                current.saturating_sub(100).max(100)
            }
        }
        other => other.parse().map_err(|_| format!("unrecognized font weight `{weight}`"))?,
    })
}

fn parse_stretch(stretch: &str) -> Res<u8> {
    const NAMES: [&str; 9] = [
        "ultracondensed",
        "extracondensed",
        "condensed",
        "semicondensed",
        "normal",
        "semiexpanded",
        "expanded",
        "extraexpanded",
        "ultraexpanded",
    ];
    let name = stretch.to_lowercase().replace('-', "");
    match name.as_str() {
        "any" | "undefined" => Ok(0),
        name => NAMES
            .iter()
            .position(|n| *n == name)
            .map(|i| i as u8 + 1)
            .ok_or_else(|| format!("unrecognized font stretch `{stretch}`").into()),
    }
}

fn parse_align(align: &str) -> Res<Option<Align>> {
    Ok(match align.to_lowercase().as_str() {
        "left" | "start" => Some(Align::Left),
        "center" | "middle" => Some(Align::Center),
        "right" | "end" => Some(Align::Right),
        "undefined" => None,
        _ => return Err(format!("unrecognized text alignment `{align}`").into()),
    })
}

/// `none` is no gravity: text starts at its position
fn parse_gravity(gravity: &str) -> Res<Option<Gravity>> {
    Ok(Some(match gravity.to_lowercase().as_str() {
        "none" | "undefined" | "forget" => return Ok(None),
        "northwest" => Gravity::TopLeft,
        "north" => Gravity::Top,
        "northeast" => Gravity::TopRight,
        "west" => Gravity::Left,
        "center" | "centre" => Gravity::Center,
        "east" => Gravity::Right,
        "southwest" => Gravity::BottomLeft,
        "south" => Gravity::Bottom,
        "southeast" => Gravity::BottomRight,
        _ => return Err(format!("unrecognized gravity type `{gravity}`").into()),
    }))
}

/// Replace the escapes ImageMagick has in text: `\n` for a new line, `%w` and `%h` for the
/// width and height in `size`, `%%` for a percent sign and `\\` for a backslash
#[must_use]
pub fn expand_escapes(text: &str, size: (usize, usize)) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let replacement = [
            ("\\n", "\n".to_string()),
            ("\\r", "\r".to_string()),
            ("\\\\", "\\".to_string()),
            ("%%", "%".to_string()),
            ("%w", size.0.to_string()),
            ("%h", size.1.to_string()),
            ("%[width]", size.0.to_string()),
            ("%[height]", size.1.to_string()),
        ]
        .into_iter()
        .find(|(escape, _)| rest.starts_with(escape));
        if let Some((escape, value)) = replacement {
            out.push_str(&value);
            rest = &rest[escape.len()..];
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

/// A running drawing string
struct Program {
    /// What is between `push` and `pop` of named definitions, by name
    macros: BTreeMap<String, String>,
    /// Patterns and gradients
    tiles: BTreeMap<String, TileSource>,
    uses: usize,
}

#[derive(Clone)]
struct TileSource {
    body: String,
    radial: bool,
    size: (usize, usize),
}

impl Program {
    /// Draw `source` onto `image`, which is RGBA
    fn run(
        &mut self, image: &mut Image, source: &str, base: &Context, radial: bool, depth: usize,
    ) -> Res {
        let mut stack = vec![base.clone()];
        let mut stops = vec![];
        self.collect(source)?;
        self.step_through(image, source, base, &mut stack, &mut stops, depth)?;
        // gradient stops outside of a definition fill the whole image
        if stops.len() > 1 {
            gradient(image, &stops, radial)?;
        }
        Ok(())
    }

    /// Find named definitions, which can be used before they come
    fn collect(&mut self, source: &str) -> Res {
        let mut tokens = Tokens::new(source);
        while let Some(token) = tokens.next() {
            if token.quoted || !token.text.eq_ignore_ascii_case("push") {
                continue;
            }
            let kind = tokens.next().map(|t| t.text.to_lowercase()).unwrap_or_default();
            let mut inner = tokens;
            let named = matches!(kind.as_str(), "class" | "clip-path" | "mask" | "symbol")
                || inner.peek().is_some_and(|t| t.quoted);
            if named {
                if let Some(name) = inner.next() {
                    // unbalanced ones are reported when running
                    if let Ok(body) = inner.block() {
                        self.macros.insert(name.text, body.to_string());
                    }
                }
            }
        }
        Ok(())
    }

    fn enter(&mut self, name: &str, depth: usize) -> Res<String> {
        self.uses += 1;
        if depth >= MAX_DEPTH || self.uses > MAX_USES {
            return Err(format!("definitions are nested too deeply at `{name}`").into());
        }
        self.macros.get(name).cloned().ok_or_else(|| format!("`{name}` is not defined").into())
    }

    fn step_through(
        &mut self, image: &mut Image, source: &str, base: &Context, stack: &mut Vec<Context>,
        stops: &mut Vec<Stop>, depth: usize,
    ) -> Res {
        let bottom = stack.len();
        let mut tokens = Tokens::new(source);
        // `defs` and `symbol` that are open
        let mut hidden = 0;
        loop {
            let depth_of_stack = stack.len();
            tokens.skip_filler();
            let Some(token) = tokens.next() else { break };
            let keyword = token.text.to_lowercase();
            if token.quoted {
                return Err(format!("expected a drawing primitive, got `{}`", token.text).into());
            }
            let context = stack.last_mut().ok_or("no graphic context")?;
            match keyword.as_str() {
                "push" => {
                    let kind = tokens.argument("what to push")?.to_lowercase();
                    match kind.as_str() {
                        "graphic-context" => {
                            // it can have a name
                            if tokens.peek().is_some_and(|t| t.quoted) {
                                tokens.next();
                            }
                            let copy = context.clone();
                            if depth_of_stack > 1000 {
                                return Err("graphic contexts are nested too deeply".into());
                            }
                            stack.push(copy);
                        }
                        "defs" => {
                            hidden += 1;
                            context.visible = false;
                        }
                        // these are drawn when they are used, `collect` has them
                        "class" | "clip-path" | "mask" | "symbol" => {
                            tokens.argument("a name")?;
                            tokens.block()?;
                        }
                        "pattern" => {
                            let name = tokens.argument("a name")?;
                            // ImageMagick doesn't use the position either
                            tokens.point()?;
                            let (w, h) = tokens.point()?;
                            let (w, h) = ((w + 0.5).floor(), (h + 0.5).floor());
                            if !(1.0..=1e5).contains(&w) || !(1.0..=1e5).contains(&h) || w * h > 1e9
                            {
                                return Err(format!("invalid pattern size {w}x{h}").into());
                            }
                            let source = TileSource {
                                body: tokens.block()?.to_string(),
                                radial: false,
                                size: (w as usize, h as usize),
                            };
                            self.tiles.insert(name, source);
                        }
                        "gradient" => {
                            let name = tokens.argument("a name")?;
                            let kind = tokens.argument("linear or radial")?.to_lowercase();
                            let radial = match kind.as_str() {
                                "linear" => false,
                                "radial" => true,
                                _ => {
                                    return Err(
                                        format!("unrecognized gradient type `{kind}`").into()
                                    )
                                }
                            };
                            let from = context.style.transform.map(tokens.point()?);
                            let to = context.style.transform.map(tokens.point()?);
                            let radius = if radial { tokens.number()? } else { 0.0 };
                            let radius = radius * context.style.transform.scale();
                            let mut size =
                                ((to.0 - from.0 + 1.0).abs(), (to.1 - from.1 + 1.0).abs());
                            if radial && radius > 0.0 {
                                // ImageMagick ignores the radius
                                size = (2.0 * radius + 1.0, 2.0 * radius + 1.0);
                            }
                            if size.0 > 1e5 || size.1 > 1e5 || size.0 * size.1 > 1e9 {
                                return Err(
                                    format!("invalid gradient size {}x{}", size.0, size.1).into()
                                );
                            }
                            let source = TileSource {
                                body: tokens.block()?.to_string(),
                                radial,
                                size: (size.0.max(1.0) as usize, size.1.max(1.0) as usize),
                            };
                            self.tiles.insert(name, source);
                        }
                        _ => return Err(format!("`push {kind}` is not supported").into()),
                    }
                }
                "pop" => {
                    let kind = tokens.argument("what to pop")?.to_lowercase();
                    match kind.as_str() {
                        "graphic-context" if depth_of_stack > bottom => {
                            stack.pop();
                        }
                        "graphic-context" => {
                            return Err("`pop graphic-context` without `push`".into())
                        }
                        "defs" if hidden > 0 => {
                            hidden -= 1;
                            context.visible = base.visible && hidden == 0;
                        }
                        _ => return Err(format!("`pop {kind}` without `push`").into()),
                    }
                }
                "class" => {
                    let name = tokens.argument("a name")?;
                    let body = self.enter(&name, depth)?;
                    self.step_through(image, &body, base, stack, stops, depth + 1)?;
                }
                "use" => {
                    let name = tokens.argument("a name")?;
                    let context = context.clone();
                    let body = self.enter(&name, depth)?;
                    self.run(image, &body, &context, false, depth + 1)?;
                }
                "clip-path" | "mask" => {
                    let name = tokens.argument("a name")?;
                    let clip = if name.eq_ignore_ascii_case("none") {
                        None
                    } else {
                        let is_clip = keyword == "clip-path";
                        let mut inner = context.clone();
                        inner.style = Style {
                            fill: Paint::color([1.0; 4]),
                            stroke: Paint::NONE,
                            stroke_width: 0.0,
                            clip: None,
                            ..inner.style
                        };
                        inner.mask = None;
                        inner.visible = true;
                        inner.clipping = is_clip;
                        let body = self.enter(&name, depth)?;
                        let (w, h) = image.dimensions();
                        let mut shape = Image::fill(0_u8, ColorSpace::RGBA, w, h);
                        self.run(&mut shape, &body, &inner, false, depth + 1)?;
                        let alpha = shape.channels_ref(false)[3].as_bytes().to_vec();
                        // ImageMagick's masks hide what is drawn in them
                        let alpha =
                            if is_clip { alpha } else { alpha.iter().map(|a| 255 - a).collect() };
                        Some(Clip::new(w, h, alpha)?)
                    };
                    let context = stack.last_mut().ok_or("no graphic context")?;
                    if keyword == "mask" {
                        context.mask = clip;
                    } else {
                        context.style.clip = clip;
                    }
                }
                "fill" | "stroke" => {
                    let name = tokens.argument("a color")?;
                    // url(#name)
                    let name = name
                        .strip_prefix("url(#")
                        .and_then(|n| n.strip_suffix(')'))
                        .unwrap_or(&name);
                    if context.clipping {
                        continue;
                    }
                    let is_fill = keyword == "fill";
                    let opacity =
                        if is_fill { context.fill_opacity } else { context.stroke_opacity };
                    let paint = if let Some(source) = self.tiles.get(name).cloned() {
                        self.enter_tile(name, depth)?;
                        let (w, h) = source.size;
                        let mut tile = Image::fill(0_u8, ColorSpace::RGBA, w, h);
                        let mut plain = base.clone();
                        (plain.style.clip, plain.mask, plain.visible) = (None, None, true);
                        self.run(&mut tile, &source.body, &plain, source.radial, depth + 1)?;
                        Paint::tile(&tile)?.with_opacity(opacity)
                    } else {
                        let color = Paint::color(parse_color(name)?);
                        if opacity < 1.0 {
                            color.with_opacity(opacity)
                        } else {
                            color
                        }
                    };
                    let context = stack.last_mut().ok_or("no graphic context")?;
                    if is_fill {
                        context.style.fill = paint;
                    } else {
                        context.style.stroke = paint;
                    }
                }
                "stop-color" => {
                    let color = parse_color(&tokens.argument("a color")?)?;
                    stops.push((color, tokens.fraction()? as f32));
                }
                "image" => return Err("a drawing can't load images, composite them instead".into()),
                "color" | "alpha" | "matte" => {
                    let (x, y) = context.style.transform.map(tokens.point()?);
                    let method = tokens.argument("a paint method")?;
                    let method = match method.to_lowercase().as_str() {
                        "point" => Method::Point,
                        "replace" => Method::Like,
                        "floodfill" => Method::Connected,
                        "filltoborder" => Method::UpTo(context.border),
                        "reset" => Method::All,
                        _ => return Err(format!("unrecognized paint method `{method}`").into()),
                    };
                    if context.visible {
                        let position = ((x - 0.5).ceil() as i64, (y - 0.5).ceil() as i64);
                        let select = Select { fuzz: context.fuzz, ..Select::new(method, position) };
                        let (fill, clip) = (&context.style.fill, context.clip());
                        paint_pixels(image, &select, fill, keyword != "color", clip.as_ref())?;
                    }
                }
                "text" => {
                    let position = context.style.transform.map(tokens.point()?);
                    let text = expand_escapes(&tokens.argument("text")?, image.dimensions());
                    if context.visible {
                        draw_text(image, &text, position, &context.text, &context.final_style())?;
                    }
                }
                "point" => {
                    let (x, y) = context.style.transform.map(tokens.point()?);
                    let (x, y) = ((x - 0.5).ceil(), (y - 0.5).ceil());
                    let pixel = Rect::from_xywh(x as f32, y as f32, 1.0, 1.0)
                        .map(PathBuilder::from_rect)
                        .and_then(limited);
                    if let (Some(path), true) = (pixel, context.visible) {
                        let clip = context.clip();
                        let fill = Fill {
                            rule: FillRule::Winding,
                            grow: 0.0,
                            antialias: false,
                            origin: (0, 0),
                            clip: clip.as_ref(),
                        };
                        fill_path(image, &path, &context.style.fill, &fill)?;
                    }
                }
                _ => {
                    if let Some(shape) = shape(&keyword, &mut tokens)? {
                        // report mistakes in definitions too
                        let path = shape.map_or(Ok(None), |s| s.to_path())?;
                        if context.visible {
                            draw_shape(image, path, &context.final_style())?;
                        }
                    } else if !setting(&keyword, &mut tokens, context)? {
                        let error = format!("unrecognized drawing primitive `{}`", token.text);
                        return Err(error.into());
                    }
                }
            }
        }
        if stack.len() > bottom {
            return Err("`push graphic-context` without `pop`".into());
        }
        Ok(())
    }

    fn enter_tile(&mut self, name: &str, depth: usize) -> Res {
        self.uses += 1;
        if depth >= MAX_DEPTH || self.uses > MAX_USES {
            return Err(format!("definitions are nested too deeply at `{name}`").into());
        }
        Ok(())
    }
}

/// Read a primitive that is a shape. The outer `None` is another keyword, the inner one an
/// empty path.
fn shape(keyword: &str, tokens: &mut Tokens) -> Res<Option<Option<Shape>>> {
    const SHAPES: [&str; 10] = [
        "line",
        "rectangle",
        "roundrectangle",
        "arc",
        "ellipse",
        "circle",
        "polyline",
        "polygon",
        "bezier",
        "path",
    ];
    if !SHAPES.contains(&keyword) {
        return Ok(None);
    }
    if keyword == "path" {
        let path = svg_path(&tokens.argument("a path")?)?;
        return Ok(Some(path.map(Shape::Path)));
    }
    let points = tokens.points()?;
    let shape = match (keyword, points.as_slice()) {
        ("line", &[a, b]) => Shape::Line(a, b),
        ("rectangle", &[a, b]) => Shape::Rectangle(a, b),
        ("roundrectangle", &[a, b, r]) => Shape::RoundRectangle(a, b, r),
        ("arc", &[a, b, angles]) => {
            let center = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            let radii = ((b.0 - a.0).abs() / 2.0, (b.1 - a.1).abs() / 2.0);
            Shape::Arc(center, radii, angles)
        }
        ("ellipse", &[center, radii, angles]) => Shape::Arc(center, radii, angles),
        // the second point is on the edge
        ("circle", &[center, edge]) => {
            Shape::Circle(center, (edge.0 - center.0).hypot(edge.1 - center.1))
        }
        ("polyline", points) if !points.is_empty() => Shape::Polyline(points.to_vec()),
        ("polygon", points) if points.len() >= 3 => Shape::Polygon(points.to_vec()),
        ("bezier", points) if points.len() >= 3 => Shape::Bezier(points.to_vec()),
        _ => return Err(format!("`{keyword}` can't have {} points", points.len()).into()),
    };
    Ok(Some(Some(shape)))
}

/// Read a setting that only changes the context, false if it is not one
fn setting(keyword: &str, tokens: &mut Tokens, c: &mut Context) -> Res<bool> {
    let mut transform = |t: Affine| c.style.transform = c.style.transform.then(&t);
    let on = |v: f64| v != 0.0;
    match keyword {
        "affine" => {
            let mut v = [0.0; 6];
            for v in &mut v {
                *v = tokens.number()?;
            }
            let [sx, rx, ry, sy, tx, ty] = v;
            transform(Affine { sx, rx, ry, sy, tx, ty });
        }
        "rotate" => {
            let angle = tokens.number()?;
            transform(Affine::rotation(angle));
        }
        "scale" => {
            let (sx, sy) = tokens.point()?;
            transform(Affine::scaling(sx, sy));
        }
        "skewx" => {
            let ry = (tokens.number()? % 360.0).to_radians().tan();
            transform(Affine { ry, ..Affine::IDENTITY });
        }
        "skewy" => {
            let rx = (tokens.number()? % 360.0).to_radians().tan();
            transform(Affine { rx, ..Affine::IDENTITY });
        }
        "translate" => {
            let (tx, ty) = tokens.point()?;
            transform(Affine::translation(tx, ty));
        }
        "border-color" => c.border = parse_color(&tokens.argument("a color")?)?,
        "fill-opacity" | "stroke-opacity" | "opacity" => {
            let opacity = tokens.fraction()?;
            if !c.clipping {
                c.set_opacity(opacity, keyword != "stroke-opacity", keyword != "fill-opacity");
            }
        }
        "fill-rule" | "clip-rule" => {
            let rule = tokens.argument("a fill rule")?;
            c.style.fill_rule = match rule.to_lowercase().as_str() {
                "evenodd" => FillRule::EvenOdd,
                "nonzero" => FillRule::Winding,
                _ => return Err(format!("unrecognized fill rule `{rule}`").into()),
            };
        }
        "stroke-width" => {
            let width = tokens.number()?;
            if width < 0.0 {
                return Err(format!("invalid stroke width `{width}`").into());
            }
            c.style.stroke_width = width;
        }
        "stroke-linecap" => {
            let cap = tokens.argument("a line cap")?;
            c.style.line_cap = match cap.to_lowercase().as_str() {
                "butt" => LineCap::Butt,
                "round" => LineCap::Round,
                "square" => LineCap::Square,
                _ => return Err(format!("unrecognized line cap `{cap}`").into()),
            };
        }
        "stroke-linejoin" => {
            let join = tokens.argument("a line join")?;
            c.style.line_join = match join.to_lowercase().as_str() {
                "miter" => LineJoin::Miter,
                "round" => LineJoin::Round,
                "bevel" => LineJoin::Bevel,
                _ => return Err(format!("unrecognized line join `{join}`").into()),
            };
        }
        "stroke-miterlimit" => c.style.miter_limit = tokens.number()?,
        "stroke-dasharray" => {
            c.style.dashes.clear();
            if tokens.at_number() {
                while tokens.at_number() {
                    let dash = tokens.number()?;
                    if dash <= 0.0 {
                        return Err("dashes have to be longer than 0".into());
                    }
                    c.style.dashes.push(dash);
                }
            } else {
                let word = tokens.argument("dash lengths")?;
                if !word.eq_ignore_ascii_case("none") {
                    return Err(format!("expected dash lengths, got `{word}`").into());
                }
            }
        }
        "stroke-dashoffset" => c.style.dash_offset = tokens.number()?,
        "stroke-antialias" => c.style.antialias = on(tokens.number()?),
        "text-antialias" => c.text.antialias = on(tokens.number()?),
        "font" => {
            let font = tokens.argument("a font")?;
            c.text.font = None;
            c.text.find.name = (!font.eq_ignore_ascii_case("none")).then_some(font);
        }
        "font-family" => {
            let family = tokens.argument("a font family")?;
            c.text.font = None;
            c.text.find.family = (!family.eq_ignore_ascii_case("none")).then_some(family);
        }
        "font-size" => c.text.size = tokens.number()?,
        "font-style" => parse_style(&mut c.text.find, &tokens.argument("a font style")?)?,
        "font-weight" => {
            c.text.find.weight =
                parse_weight(c.text.find.weight, &tokens.argument("a font weight")?)?;
        }
        "font-stretch" => c.text.find.stretch = parse_stretch(&tokens.argument("a font stretch")?)?,
        "gravity" => c.text.gravity = parse_gravity(&tokens.argument("a gravity")?)?,
        "text-align" | "text-anchor" => {
            c.text.align = parse_align(&tokens.argument("an alignment")?)?;
        }
        "text-undercolor" => c.text.background = parse_color(&tokens.argument("a color")?)?,
        "decorate" => {
            let decoration = tokens.argument("a decoration")?;
            c.text.decoration = match decoration.to_lowercase().replace('-', "").as_str() {
                "none" | "undefined" => None,
                "underline" => Some(Decoration::Underline),
                "overline" => Some(Decoration::Overline),
                "linethrough" => Some(Decoration::LineThrough),
                _ => return Err(format!("unrecognized decoration `{decoration}`").into()),
            };
        }
        "kerning" => c.text.letter_spacing = tokens.number()?,
        "letter-spacing" => {
            // in widths of a space
            let spaces = tokens.number()?;
            let em = (c.text.size * c.text.density / 72.0) as f32;
            let space = c.text.find_font()?.outline(" ", em, Spacing::default()).advance;
            c.text.letter_spacing = spaces * f64::from(space.ceil());
        }
        "interword-spacing" | "word-spacing" => c.text.word_spacing = tokens.number()?,
        "interline-spacing" => c.text.line_spacing = tokens.number()?,
        "density" => c.text.density = parse_density(&tokens.argument("a density")?)?,
        "compliance" => c.svg = tokens.argument("SVG or MVG")?.eq_ignore_ascii_case("svg"),
        "encoding" => {
            let encoding = tokens.argument("an encoding")?;
            check_encoding(&encoding)?;
        }
        "direction" => check_direction(&tokens.argument("a direction")?)?,
        // no effect in ImageMagick either
        "clip-units" | "gradient-units" | "currentcolor" => {
            tokens.argument("a value")?;
        }
        "offset" => {
            tokens.fraction()?;
        }
        "viewbox" => {
            tokens.point()?;
            tokens.point()?;
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// `72` or `72x72`. Text has the same density in both directions here.
fn parse_density(density: &str) -> Res<f64> {
    density
        .split(['x', 'X'])
        .next()
        .and_then(|d| d.trim().parse::<f64>().ok())
        .filter(|d| d.is_finite() && *d > 0.0)
        .ok_or_else(|| format!("invalid density `{density}`").into())
}

/// Text is Unicode, there is nothing else to pick
fn check_encoding(encoding: &str) -> Res {
    match encoding.to_lowercase().as_str() {
        "unicode" | "utf-8" | "none" => Ok(()),
        _ => Err(format!("encoding `{encoding}` is not supported, only Unicode").into()),
    }
}

fn check_direction(direction: &str) -> Res {
    match direction.to_lowercase().as_str() {
        "left-to-right" | "undefined" => Ok(()),
        _ => {
            Err(format!("text direction `{direction}` is not supported, only left-to-right").into())
        }
    }
}

#[cfg(test)]
mod tests;
