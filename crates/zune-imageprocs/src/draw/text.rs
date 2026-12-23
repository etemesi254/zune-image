/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Text: [`DrawText`] writes it onto an image, [`Font::outline`] turns it into a path for
//! a [`Canvas`](super::Canvas).
//!
//! Characters are placed one after the other, left to right, with the font's kerning.
//! There is no shaping: scripts that need it (Arabic, Devanagari, ...), ligatures and
//! right to left text don't come out right. Color glyphs (emoji) have no outline and are
//! left out.
//!
//! # Example
//! Letters filled with something else than a color:
//! ```no_run
//! use zune_image::errors::ImageErrors;
//! use zune_imageprocs::draw::text::{Font, Spacing};
//! use zune_imageprocs::draw::tiny_skia::{FillRule, Transform};
//! use zune_imageprocs::draw::Canvas;
//!
//! let font = Font::new(std::fs::read("DejaVuSans.ttf")?, 0)?;
//! let text = font.outline("Hello", 24.0, Spacing::default());
//!
//! let mut canvas = Canvas::new(200, 40)?;
//! if let Some(path) = text.path.and_then(|p| p.transform(Transform::from_translate(10.0, 30.0))) {
//!     canvas.fill(&path, [0.0, 0.0, 0.0, 1.0], FillRule::Winding);
//! }
//! # Ok::<(), ImageErrors>(())
//! ```

use alloc::sync::Arc;

use tiny_skia::{FillRule, LineJoin, Path, PathBuilder, Rect, Transform};
use ttf_parser::{Face, GlyphId, OutlineBuilder};
use zune_core::bit_depth::BitType;
use zune_core::colorspace::ColorSpace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::OperationsTrait;

use super::color::Rgba;
use super::fonts::{self, FontSpec};
use super::render::{check_style, draw_path, fill_path, on_rgba, Fill, Res, COLORSPACES};
use super::shape::{limited, Point};
use super::style::{Paint, Style};
use crate::composite::Gravity;
use crate::prelude::*;

/// A TrueType or OpenType font
#[derive(Clone)]
pub struct Font {
    data: Vec<u8>,
    index: u32,
}

/// How far apart characters are
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Spacing {
    /// Extra pixels between characters
    pub letter: f32,
    /// Extra pixels after a space
    pub word: f32,
    /// Start characters on whole pixels, as FreeType does when it hints. Small text looks
    /// more even, but the spacing is less exact.
    pub whole_pixels: bool,
}

/// Outlined text, from [`Font::outline`]
#[derive(Clone, Debug)]
pub struct Outline {
    /// The glyphs, the start of the baseline at `(0, 0)` and y pointing down. `None` if
    /// there is nothing to draw, as for spaces.
    pub path: Option<Path>,
    /// Where the next character would start
    pub advance: f32,
}

/// Font measurements for a size, in pixels
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Metrics {
    /// Height above the baseline
    pub ascent: f32,
    /// Depth below the baseline, normally negative
    pub descent: f32,
    /// Middle of the underline from the baseline, normally negative
    pub underline_position: f32,
    /// Thickness of the underline
    pub underline_thickness: f32,
}

impl core::fmt::Debug for Font {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Font").field("bytes", &self.data.len()).field("index", &self.index).finish()
    }
}

/// The text of a name record: UTF-16 for Unicode and Windows names, Mac Roman read as
/// Latin-1 for the old Macintosh ones
fn name_text(record: &ttf_parser::name::Name<'_>) -> Option<String> {
    let text: String = if record.is_unicode() {
        let units = record.name.chunks_exact(2).map(|b| u16::from_be_bytes([b[0], b[1]]));
        char::decode_utf16(units).collect::<Result<String, _>>().ok()?
    } else if record.platform_id == ttf_parser::PlatformId::Macintosh && record.encoding_id == 0 {
        record.name.iter().map(|&b| char::from(b)).collect()
    } else {
        return None;
    };
    let text = text.trim().to_string();
    (!text.is_empty()).then_some(text)
}

impl Font {
    /// Read a font. `index` picks one of a collection (`.ttc`), otherwise it is 0
    ///
    /// # Errors
    /// If the font can't be parsed
    pub fn new(data: Vec<u8>, index: u32) -> Result<Font, ImageErrors> {
        Face::parse(&data, index)
            .map_err(|e| ImageErrors::GenericString(format!("Cannot read the font: {e}")))?;
        Ok(Font { data, index })
    }

    fn face(&self) -> Face<'_> {
        Face::parse(&self.data, self.index).expect("parsed in new()")
    }

    /// What the font says it is: its family, names, weight and style
    #[must_use]
    pub fn names(&self) -> fonts::FontNames {
        use ttf_parser::name_id;

        let face = self.face();
        // English names first, then any other that can be read
        let name = |ids: &[u16]| -> String {
            let english = |n: &ttf_parser::name::Name<'_>| {
                n.language_id == 0x409 || (n.platform_id == ttf_parser::PlatformId::Macintosh && n.language_id == 0)
            };
            for &id in ids {
                let mut found = None;
                for record in face.names() {
                    if record.name_id != id {
                        continue;
                    }
                    let Some(text) = name_text(&record) else { continue };
                    if english(&record) {
                        return text;
                    }
                    found.get_or_insert(text);
                }
                if let Some(text) = found {
                    return text;
                }
            }
            String::new()
        };
        let family = name(&[name_id::TYPOGRAPHIC_FAMILY, name_id::FAMILY]);
        let full_name = name(&[name_id::FULL_NAME]);
        // many oblique fonts only set the italic flag, and say Oblique in their style
        let style = name(&[name_id::TYPOGRAPHIC_SUBFAMILY, name_id::SUBFAMILY]).to_lowercase();
        let oblique = face.is_oblique() || (face.is_italic() && style.contains("oblique"));
        fonts::FontNames {
            full_name: if full_name.is_empty() { family.clone() } else { full_name },
            family,
            postscript_name: name(&[name_id::POST_SCRIPT_NAME]),
            weight: face.weight().to_number(),
            italic: face.is_italic() && !oblique,
            oblique,
        }
    }

    /// The font's measurements at `size` pixels per em
    #[must_use]
    pub fn metrics(&self, size: f32) -> Metrics {
        let face = self.face();
        let scale = size / f32::from(face.units_per_em());
        let underline = face.underline_metrics();
        Metrics {
            ascent: f32::from(face.ascender()) * scale,
            descent: f32::from(face.descender()) * scale,
            underline_position: underline.map_or(-0.1 * size, |u| f32::from(u.position) * scale),
            underline_thickness: underline.map_or(0.05 * size, |u| f32::from(u.thickness) * scale),
        }
    }

    /// The outline of one line of `text`, at `size` pixels per em
    ///
    /// A character the font doesn't have is drawn as the font's symbol for that.
    #[must_use]
    pub fn outline(&self, text: &str, size: f32, spacing: Spacing) -> Outline {
        let face = self.face();
        let scale = size / f32::from(face.units_per_em());
        let snap = |v: f32| if spacing.whole_pixels { v.round() } else { v };
        // FreeType also kerns small text less
        let kern_scale = if spacing.whole_pixels { scale * (size / 25.0).min(1.0) } else { scale };
        let mut pen = Pen { path: PathBuilder::new(), scale, x: 0.0 };
        let mut previous: Option<GlyphId> = None;
        for character in text.chars() {
            let glyph = face.glyph_index(character).unwrap_or(GlyphId(0));
            if let Some(previous) = previous {
                pen.x += snap(kerning(&face, previous, glyph) * kern_scale) + spacing.letter;
            }
            // glyphs without an outline are only an advance
            let _ = face.outline_glyph(glyph, &mut pen);
            pen.x += snap(f32::from(face.glyph_hor_advance(glyph).unwrap_or(0)) * scale);
            if character == ' ' {
                pen.x += spacing.word;
            }
            previous = Some(glyph);
        }
        Outline { advance: pen.x, path: pen.path.finish() }
    }
}

/// Kerning from the `kern` table, in font units
fn kerning(face: &Face<'_>, left: GlyphId, right: GlyphId) -> f32 {
    let Some(table) = face.tables().kern else {
        return 0.0;
    };
    table
        .subtables
        .into_iter()
        .filter(|t| t.horizontal && !t.variable && !t.has_cross_stream)
        .find_map(|t| t.glyphs_kerning(left, right))
        .map_or(0.0, f32::from)
}

/// Collects glyph outlines, scaled and with y pointing down
struct Pen {
    path: PathBuilder,
    scale: f32,
    x: f32,
}

impl Pen {
    fn map(&self, x: f32, y: f32) -> (f32, f32) {
        (self.x + x * self.scale, -y * self.scale)
    }
}

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.map(x, y);
        self.path.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.map(x, y);
        self.path.line_to(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let ((x1, y1), (x, y)) = (self.map(x1, y1), self.map(x, y));
        self.path.quad_to(x1, y1, x, y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let ((x1, y1), (x2, y2), (x, y)) = (self.map(x1, y1), self.map(x2, y2), self.map(x, y));
        self.path.cubic_to(x1, y1, x2, y2, x, y);
    }

    fn close(&mut self) {
        self.path.close();
    }
}

/// Where text is relative to its position
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Align {
    /// It starts there
    Left,
    /// Its middle is there
    Center,
    /// It ends there
    Right,
}

/// A line along text
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[allow(missing_docs)]
pub enum Decoration {
    Underline,
    Overline,
    LineThrough,
}

/// Font and layout for [`DrawText`]
///
/// # Example
/// ```
/// use zune_imageprocs::draw::text::TextStyle;
///
/// let style = TextStyle { size: 24.0, line_spacing: 4.0, ..TextStyle::default() };
/// ```
#[derive(Clone, Debug)]
pub struct TextStyle {
    /// The font. Without one, `find` is used to get an installed one.
    pub font: Option<Arc<Font>>,
    /// Which font to look for
    pub find: FontSpec,
    /// Size of the letters in points, which are pixels at a density of 72
    pub size: f64,
    /// Pixels per inch
    pub density: f64,
    /// Which part of the image the position is relative to. Without it, the position is the
    /// start of the baseline from the top left corner.
    pub gravity: Option<Gravity>,
    /// Where the text is relative to the position. This turns `gravity` off.
    pub align: Option<Align>,
    /// A line along the text, in the color of the outline or the filling
    pub decoration: Option<Decoration>,
    /// Color behind the text
    pub background: Rgba,
    /// Extra pixels between letters
    pub letter_spacing: f64,
    /// Width of spaces in pixels, 0 for the font's own
    pub word_spacing: f64,
    /// Extra pixels between lines
    pub line_spacing: f64,
    /// Smooth edges
    pub antialias: bool,
}

impl Default for TextStyle {
    fn default() -> TextStyle {
        TextStyle {
            font: None,
            find: FontSpec::default(),
            size: 12.0,
            density: 72.0,
            gravity: None,
            align: None,
            decoration: None,
            background: [0.0; 4],
            letter_spacing: 0.0,
            word_spacing: 0.0,
            line_spacing: 0.0,
            antialias: true,
        }
    }
}

impl TextStyle {
    /// The font that is used
    ///
    /// # Errors
    /// If it can't be found or read
    pub fn find_font(&self) -> Result<Arc<Font>, ImageErrors> {
        match &self.font {
            Some(font) => Ok(font.clone()),
            None => fonts::find(&self.find),
        }
    }
}

/// Write text onto an image, one or more lines.
///
/// Letters start on whole pixels and are not hinted. An image without alpha stays that
/// way, a grayscale image becomes RGB if the text is not gray.
///
/// # Example
/// ```no_run
/// use std::sync::Arc;
///
/// use zune_image::errors::ImageErrors;
/// use zune_image::image::Image;
/// use zune_image::traits::OperationsTrait;
/// use zune_imageprocs::composite::Gravity;
/// use zune_imageprocs::draw::text::{DrawText, Font, TextStyle};
/// use zune_imageprocs::draw::Style;
///
/// let look = TextStyle {
///     font: Some(Arc::new(Font::new(std::fs::read("DejaVuSans.ttf")?, 0)?)),
///     size: 32.0,
///     gravity: Some(Gravity::Bottom),
///     ..TextStyle::default()
/// };
/// let mut photo = Image::open("photo.jpg")?;
/// // 12 pixels above the bottom edge
/// DrawText::new("A caption", (0.0, 12.0), look)
///     .with_style(Style::filled([1.0; 4]))
///     .execute(&mut photo)?;
/// # Ok::<(), ImageErrors>(())
/// ```
#[derive(Clone, Debug)]
pub struct DrawText {
    text: String,
    position: Point,
    look: TextStyle,
    style: Style,
}

impl DrawText {
    /// Write `text` in black. For what the position means, see [`TextStyle::gravity`] and
    /// [`TextStyle::align`].
    #[must_use]
    pub fn new(text: impl Into<String>, position: Point, look: TextStyle) -> DrawText {
        DrawText { text: text.into(), position, look, style: Style::default() }
    }

    /// Set what to fill and outline the letters with. The style's transformation rotates and
    /// scales the text around its position. It doesn't move it.
    #[must_use]
    pub fn with_style(mut self, style: Style) -> DrawText {
        self.style = style;
        self
    }
}

impl OperationsTrait for DrawText {
    fn name(&self) -> &'static str {
        "Draw text"
    }

    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        check_style(image, &self.style)?;
        let look = &self.look;
        let numbers = [
            look.size,
            look.density,
            look.letter_spacing,
            look.word_spacing,
            look.line_spacing,
            self.position.0,
            self.position.1,
        ];
        if !numbers.iter().all(|v| v.is_finite()) || look.size < 0.0 {
            return Err("the size, spacing and position of text have to be finite, and the size not negative".into());
        }
        on_rgba(image, |image| draw_text(image, &self.text, self.position, &self.look, &self.style))
    }

    fn supported_colorspaces(&self) -> &'static [ColorSpace] {
        COLORSPACES
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }
}

/// One or more lines of text
pub(super) fn draw_text(
    image: &mut Image, text: &str, position: Point, look: &TextStyle, style: &Style,
) -> Res {
    let size = image.dimensions();
    let (w, h) = (size.0 as f64, size.1 as f64);
    let font = look.find_font()?;
    let em = look.size * look.density / 72.0;
    let metrics = font.metrics(em as f32);
    let (ascent, descent) = (f64::from(metrics.ascent).ceil(), f64::from(metrics.descent).floor());
    let mut spacing = Spacing { letter: look.letter_spacing as f32, word: 0.0, whole_pixels: true };
    if look.word_spacing != 0.0 {
        // this is the whole width of a space, not added to it
        let space = font.outline(" ", em as f32, Spacing { letter: 0.0, ..spacing }).advance;
        spacing.word = look.word_spacing as f32 - space;
    }

    let line_height = (ascent - descent + 0.5).floor();
    let line_height = (line_height + look.line_spacing + 0.5).floor();
    let lines: Vec<&str> = text.split('\n').collect();
    // from the first line to the last
    let block = (lines.len() - 1) as f64 * line_height;
    let a = style.transform;
    let clip = style.clip.as_ref();
    let mut first_top = None;
    let plain = |antialias: bool| Fill {
        rule: FillRule::Winding,
        grow: 0.0,
        antialias,
        origin: (0, 0),
        clip,
    };

    for (i, line) in lines.iter().enumerate() {
        if line.is_empty() {
            continue;
        }
        let outline = font.outline(line, em as f32, spacing);
        let bounds = outline.path.as_ref().map(Path::bounds);
        let width = f64::from(bounds.map_or(0.0, |b| b.right()).max(outline.advance)).ceil();
        // from the baseline to the highest letter. ImageMagick doesn't measure the lines
        // after the first one for the northwest
        let mut top = f64::from(bounds.map_or(0.0, |b| -b.top())).max(0.0);
        let first_top = *first_top.get_or_insert(top);
        if look.gravity == Some(Gravity::TopLeft) {
            top = first_top;
        }

        // where the baseline starts, before the rotation: how far to go back along it, and
        // down from the anchor
        let down = i as f64 * line_height;
        let middle = (ascent + descent - block) / 2.0;
        let (mut anchor, back, below) = match (look.align, look.gravity) {
            (Some(Align::Center), _) => (position, width / 2.0, down),
            (Some(Align::Right), _) => (position, width, down),
            (Some(Align::Left), _) | (None, None) => (position, 0.0, down),
            (None, Some(gravity)) => {
                use Gravity::{
                    Bottom, BottomLeft, BottomRight, Center, Left, Right, Top, TopLeft, TopRight,
                };
                let (x, y) = position;
                let (ax, back) = match gravity {
                    TopLeft | Left | BottomLeft => (x, 0.0),
                    Top | Center | Bottom => (w / 2.0 + x, width / 2.0),
                    TopRight | Right | BottomRight => (w - x - 1.0, width),
                };
                let (ay, below) = match gravity {
                    TopLeft | Top | TopRight => (y + top - ascent, ascent + down),
                    Left | Center | Right => (h / 2.0 + y, middle + down),
                    BottomLeft | Bottom | BottomRight => (h - y + descent, down - block),
                };
                ((ax, ay), back, below)
            }
        };
        anchor = a.at(anchor).map((-back, below));

        // a bar along the baseline
        let bar = |image: &mut Image, paint: &Paint, top: f64, height: f64| -> Res {
            let path = Rect::from_xywh(0.0, top as f32, outline.advance, height as f32)
                .map(PathBuilder::from_rect)
                .and_then(|p| p.transform(a.at(anchor).transform(0.0)))
                .and_then(limited);
            match path {
                Some(path) => fill_path(image, &path, paint, &plain(style.antialias)),
                None => Ok(()),
            }
        };
        if look.background[3] > 0.0 {
            bar(image, &Paint::color(look.background), -ascent, line_height)?;
        }
        if let Some(decoration) = look.decoration {
            let underline = f64::from(metrics.underline_position);
            let thickness = f64::from(metrics.underline_thickness).max(1.0);
            let y = match decoration {
                Decoration::Underline => -underline,
                Decoration::Overline => underline - ascent - descent,
                Decoration::LineThrough => -(line_height + underline + descent * 2.0) / 2.0,
            };
            let paint = if style.stroke.is_visible() { &style.stroke } else { &style.fill };
            bar(image, paint, y + 0.5 - thickness / 2.0, thickness)?;
        }

        let Some(glyphs) = &outline.path else { continue };
        // glyphs start on whole pixels
        let place = a.at(((anchor.0 - 0.5).ceil(), (anchor.1 - 0.5).ceil()));
        let path = glyphs.clone().transform(place.transform(0.0)).and_then(limited);
        let Some(path) = path else { continue };
        if style.fill.is_visible() {
            fill_path(image, &path, &style.fill, &plain(look.antialias))?;
        }
        if style.stroke.is_visible() {
            let outlined = Style {
                fill: Paint::NONE,
                line_join: LineJoin::Round,
                dashes: Vec::new(),
                ..style.clone()
            };
            // the outline is a shape, whose coordinates are pixel centers
            if let Some(path) = path.transform(Transform::from_translate(0.5, 0.5)) {
                draw_path(image, &path, &outlined)?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_other_files() {
        assert!(Font::new(b"not a font".to_vec(), 0).is_err());
        assert!(Font::new(vec![], 0).is_err());
    }
}
