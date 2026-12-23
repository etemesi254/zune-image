/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Finds fonts for text: fonts that were [added](add), files, and installed fonts, by name
//! or by family and style.
//!
//! Added fonts work everywhere, also without `std` and in WebAssembly, where there are no
//! files or installed fonts. Files need the `std` feature, installed fonts the
//! `system-fonts` feature.

use alloc::sync::Arc;

use zune_image::errors::ImageErrors;

use super::text::Font;
use crate::prelude::*;

/// Which font to look for, among files and installed fonts
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FontSpec {
    /// A file, or the name of an installed font such as `DejaVu-Sans-Bold`
    pub name: Option<String>,
    /// A family such as `DejaVu Sans` or `serif`. This and the rest are only used without
    /// a name.
    pub family: Option<String>,
    /// A slanted font with letters of its own
    pub italic: bool,
    /// A slanted font
    pub oblique: bool,
    /// 100 to 900, 0 for normal
    pub weight: u16,
    /// 1 (ultra condensed) to 9 (ultra expanded), 0 for normal
    pub stretch: u8,
}

/// What a font says it is, from [`Font::names`]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FontNames {
    /// The family, such as `DejaVu Sans`
    pub family: String,
    /// The family and the style, such as `DejaVu Sans Bold Oblique`
    pub full_name: String,
    /// The PostScript name, such as `DejaVuSans-BoldOblique`
    pub postscript_name: String,
    /// 100 to 900, 400 is normal
    pub weight: u16,
    /// A slanted font with letters of its own
    pub italic: bool,
    /// A slanted font
    pub oblique: bool,
}

struct Added {
    font: Arc<Font>,
    names: FontNames,
}

#[cfg(feature = "std")]
static ADDED: std::sync::Mutex<Vec<Added>> = std::sync::Mutex::new(Vec::new());
#[cfg(not(feature = "std"))]
static ADDED: spin::Mutex<Vec<Added>> = spin::Mutex::new(Vec::new());

fn with_added<R>(f: impl FnOnce(&mut Vec<Added>) -> R) -> R {
    #[cfg(feature = "std")]
    let mut added = ADDED.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    #[cfg(not(feature = "std"))]
    let mut added = ADDED.lock();
    f(&mut added)
}

/// Add a font that text can use, and return what it is called
///
/// [`find`] looks at added fonts before files and installed fonts: by name (the
/// PostScript name, the full name, or the family for its regular font), or by family,
/// weight and style. Text that names no font gets the added font closest to a regular
/// one. This is how text gets a font where there are no files or installed fonts, such as
/// in WebAssembly or without `std`.
///
/// Fonts stay added for as long as the program runs, or until [`clear`].
///
/// # Example
/// ```no_run
/// use zune_imageprocs::draw::fonts::{self, FontSpec};
/// use zune_imageprocs::draw::text::Font;
///
/// let names = fonts::add(Font::new(std::fs::read("DejaVuSans-Bold.ttf")?, 0)?);
/// assert_eq!(names.family, "DejaVu Sans");
/// let spec = FontSpec { name: Some("DejaVu Sans Bold".into()), ..FontSpec::default() };
/// assert!(fonts::find(&spec).is_ok());
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[allow(clippy::must_use_candidate)] // adding is the point, the names are extra
pub fn add(font: Font) -> FontNames {
    let names = font.names();
    let font = Arc::new(font);
    with_added(|added| added.push(Added { font, names: names.clone() }));
    names
}

/// The fonts that were added, in the order they were
#[must_use]
pub fn added() -> Vec<FontNames> {
    with_added(|added| added.iter().map(|a| a.names.clone()).collect())
}

/// Remove the fonts that were added
pub fn clear() {
    with_added(Vec::clear);
}

/// Letters and digits only, so that `DejaVu-Sans-Bold` and `DejaVu Sans Bold` are the same
fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

fn weight_word(weight: u16) -> &'static str {
    match weight {
        ..=149 => "thin",
        150..=249 => "extralight",
        250..=349 => "light",
        350..=449 => "",
        450..=549 => "medium",
        550..=649 => "semibold",
        650..=749 => "bold",
        750..=849 => "extrabold",
        _ => "black",
    }
}

fn style_word(italic: bool, oblique: bool) -> &'static str {
    match (italic, oblique) {
        (true, _) => "italic",
        (_, true) => "oblique",
        _ => "",
    }
}

/// How far a font is from the weight and style asked for, lower is closer
fn distance(names: &FontNames, spec: &FontSpec) -> u32 {
    let weight = if spec.weight == 0 { 400 } else { spec.weight };
    let slant = |italic: bool, oblique: bool| u32::from(italic) * 2 + u32::from(oblique && !italic);
    let style = slant(spec.italic, spec.oblique).abs_diff(slant(names.italic, names.oblique));
    style * 10_000 + u32::from(weight.abs_diff(names.weight))
}

/// The added font for `spec`, if there is one
fn find_added(spec: &FontSpec) -> Option<Arc<Font>> {
    with_added(|added| {
        let closest = |fonts: &mut dyn Iterator<Item = &Added>, spec: &FontSpec| {
            fonts.min_by_key(|a| distance(&a.names, spec)).map(|a| a.font.clone())
        };
        if let Some(name) = &spec.name {
            let wanted = plain(name.strip_prefix('@').unwrap_or(name));
            let named = added.iter().find(|a| {
                let n = &a.names;
                let styled = format!(
                    "{}{}{}",
                    plain(&n.family),
                    weight_word(n.weight),
                    style_word(n.italic, n.oblique)
                );
                [plain(&n.postscript_name), plain(&n.full_name), styled].contains(&wanted)
            });
            if let Some(a) = named {
                return Some(a.font.clone());
            }
            // a family's name is its regular font
            return closest(
                &mut added.iter().filter(|a| plain(&a.names.family) == wanted),
                &FontSpec::default(),
            );
        }
        let generic = |f: &str| {
            matches!(
                f.to_lowercase().as_str(),
                "serif" | "sans-serif" | "sans" | "monospace" | "cursive" | "fantasy" | "system-ui"
            )
        };
        match spec.family.as_deref() {
            Some(family) if !generic(family) => {
                let wanted = plain(family);
                closest(&mut added.iter().filter(|a| plain(&a.names.family) == wanted), spec)
            }
            // no family, or one that any font will do for
            _ => closest(&mut added.iter(), spec),
        }
    })
}

/// The error for a font that wasn't found, with the fonts that were added
fn not_found(error: ImageErrors) -> ImageErrors {
    let added = added();
    if added.is_empty() {
        return error;
    }
    let names: Vec<&str> = added.iter().map(|n| n.full_name.as_str()).collect();
    format!("{error}; the fonts added are {}", names.join(", ")).into()
}

/// Find and read a font. It is kept, so that the next time is fast.
///
/// # Errors
/// If there is no such font, or it can't be read
#[cfg(feature = "std")]
pub fn find(spec: &FontSpec) -> Result<Arc<Font>, ImageErrors> {
    if let Some(font) = find_added(spec) {
        return Ok(font);
    }
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock, PoisonError};

    static LOADED: OnceLock<Mutex<HashMap<FontSpec, Arc<Font>>>> = OnceLock::new();
    let loaded =
        || LOADED.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner);

    if let Some(font) = loaded().get(spec) {
        return Ok(font.clone());
    }
    let font = Arc::new(load(spec).map_err(not_found)?);
    loaded().insert(spec.clone(), font.clone());
    Ok(font)
}

/// Find a font among those that were [added](add); without `std` there are no files or
/// installed fonts
///
/// # Errors
/// If no font that was added fits
#[cfg(not(feature = "std"))]
pub fn find(spec: &FontSpec) -> Result<Arc<Font>, ImageErrors> {
    find_added(spec).ok_or_else(|| {
        not_found(match &spec.name {
            Some(name) => format!("font `{name}` was not added").into(),
            None => "no font was given or added".into(),
        })
    })
}

#[cfg(feature = "std")]
fn read(path: &std::path::Path) -> Result<Vec<u8>, ImageErrors> {
    std::fs::read(path).map_err(|e| format!("unable to read font `{}`: {e}", path.display()).into())
}

#[cfg(feature = "std")]
fn load(spec: &FontSpec) -> Result<Font, ImageErrors> {
    if let Some(name) = &spec.name {
        let file = std::path::Path::new(name.strip_prefix('@').unwrap_or(name));
        if file.is_file() {
            return Font::new(read(file)?, 0);
        }
    }
    #[cfg(feature = "system-fonts")]
    return system::load(spec);
    #[cfg(not(feature = "system-fonts"))]
    Err(match &spec.name {
        Some(name) => format!("there is no font file `{name}`").into(),
        None => ImageErrors::GenericStr("no font was given"),
    })
}

/// Installed fonts
#[cfg(feature = "system-fonts")]
mod system {
    use std::sync::OnceLock;

    use fontdb::{Database, FaceInfo, Family, Query, Source, Stretch, Style, Weight, ID};

    use super::*;

    /// The installed fonts, looked for once
    pub fn installed() -> &'static Database {
        static FONTS: OnceLock<Database> = OnceLock::new();
        FONTS.get_or_init(|| {
            let mut fonts = Database::new();
            fonts.load_system_fonts();
            fonts
        })
    }

    pub fn load(spec: &FontSpec) -> Result<Font, ImageErrors> {
        let Some(name) = &spec.name else {
            return installed_font(query(spec).ok_or("no fonts are installed, give a font file")?);
        };
        let wanted = plain(name);
        let faces = || installed().faces();
        let id = faces()
            .find(|face| full_names(face).any(|n| n == wanted))
            .map(|face| face.id)
            // a family's name is its regular font
            .or_else(|| {
                let family = faces().find_map(|face| {
                    face.families.iter().find(|(f, _)| plain(f) == wanted).map(|(f, _)| f.clone())
                })?;
                query(&FontSpec { family: Some(family), ..FontSpec::default() })
            })
            .ok_or_else(|| format!("font `{name}` is neither a file nor installed"))?;
        installed_font(id)
    }

    /// The names a font goes by: its PostScript name, and the family with the style added
    fn full_names(face: &FaceInfo) -> impl Iterator<Item = String> + '_ {
        let weight = weight_word(face.weight.0);
        let style = style_word(face.style == Style::Italic, face.style == Style::Oblique);
        let styled = move |family: &str| format!("{}{weight}{style}", plain(family));
        std::iter::once(plain(&face.post_script_name))
            .chain(face.families.iter().map(move |(family, _)| styled(family)))
    }

    fn query(spec: &FontSpec) -> Option<ID> {
        let fonts = installed();
        let family = spec.family.as_deref().map(|f| match f.to_lowercase().as_str() {
            "serif" => Family::Serif,
            "sans-serif" | "sans" => Family::SansSerif,
            "monospace" => Family::Monospace,
            "cursive" => Family::Cursive,
            "fantasy" => Family::Fantasy,
            _ => Family::Name(f),
        });
        let families: Vec<Family> = family
            .into_iter()
            .chain([
                Family::SansSerif,
                Family::Name("Helvetica"),
                Family::Name("DejaVu Sans"),
                Family::Name("Liberation Sans"),
                Family::Name("Noto Sans"),
            ])
            .collect();
        let stretch = match spec.stretch {
            1 => Stretch::UltraCondensed,
            2 => Stretch::ExtraCondensed,
            3 => Stretch::Condensed,
            4 => Stretch::SemiCondensed,
            6 => Stretch::SemiExpanded,
            7 => Stretch::Expanded,
            8 => Stretch::ExtraExpanded,
            9 => Stretch::UltraExpanded,
            _ => Stretch::Normal,
        };
        let style = match (spec.italic, spec.oblique) {
            (true, _) => Style::Italic,
            (_, true) => Style::Oblique,
            _ => Style::Normal,
        };
        let weight = Weight(if spec.weight == 0 { 400 } else { spec.weight });
        fonts
            .query(&Query { families: &families, weight, stretch, style })
            // any text font is better than none
            .or_else(|| {
                fonts.faces().find(|f| f.style == Style::Normal && f.weight == weight).map(|f| f.id)
            })
            .or_else(|| fonts.faces().next().map(|f| f.id))
    }

    fn installed_font(id: ID) -> Result<Font, ImageErrors> {
        let (source, index) = installed().face_source(id).ok_or("the font is gone")?;
        let data = match source {
            Source::File(path) | Source::SharedFile(path, _) => read(&path)?,
            Source::Binary(data) => data.as_ref().as_ref().to_vec(),
        };
        Font::new(data, index)
    }
}

#[cfg(all(test, feature = "system-fonts"))]
mod tests {
    use super::system::installed;
    use super::*;

    #[test]
    fn names_ignore_case_and_separators() {
        assert_eq!(plain("DejaVu-Sans Bold_Oblique"), "dejavusansboldoblique");
    }

    #[test]
    fn unknown_fonts_are_errors() {
        let spec = FontSpec { name: Some("no such font".into()), ..FontSpec::default() };
        assert!(find(&spec).is_err());
    }

    /// Installed fonts are found by the names they go by
    #[test]
    fn finds_installed_fonts() {
        for face in installed().faces().take(20) {
            let spec =
                FontSpec { name: Some(face.post_script_name.clone()), ..FontSpec::default() };
            assert!(find(&spec).is_ok(), "{}", face.post_script_name);
        }
    }
}

#[cfg(all(test, feature = "std"))]
mod added_tests {
    use super::*;

    /// DejaVu Sans, its bold and its oblique, if they are installed where Debian puts them
    fn dejavu() -> Option<[Font; 3]> {
        let dir = "/usr/share/fonts/truetype/dejavu";
        let read = |name: &str| Font::new(std::fs::read(format!("{dir}/{name}")).ok()?, 0).ok();
        Some([read("DejaVuSans.ttf")?, read("DejaVuSans-Bold.ttf")?, read("DejaVuSans-Oblique.ttf")?])
    }

    #[test]
    fn added_fonts_are_found_by_name_family_and_style() {
        let Some([regular, bold, oblique]) = dejavu() else {
            eprintln!("skipping: DejaVu Sans is not installed");
            return;
        };
        let names = bold.names();
        assert_eq!(names.family, "DejaVu Sans");
        assert_eq!(names.postscript_name, "DejaVuSans-Bold");
        assert_eq!((names.weight, names.italic, names.oblique), (700, false, false));
        assert!(oblique.names().oblique);

        // tests run in parallel, and the list is shared: only this test adds fonts
        clear();
        // the first font added isn't preferred, the closest to what is asked for is
        add(bold.clone());
        add(oblique.clone());
        add(regular.clone());
        assert_eq!(added().len(), 3);
        let find_names = |spec: FontSpec| find_added(&spec).map(|f| f.names().full_name);

        let regular_name = regular.names().full_name;
        assert_eq!(find_names(FontSpec::default()), Some(regular_name.clone()));
        let named = |n: &str| find_names(FontSpec { name: Some(n.into()), ..FontSpec::default() });
        assert_eq!(named("DejaVuSans-Bold"), Some(names.full_name.clone()));
        assert_eq!(named("dejavu sans bold"), Some(names.full_name.clone()));
        // a family is its regular font
        assert_eq!(named("DejaVu Sans"), Some(regular_name.clone()));
        assert_eq!(named("Helvetica"), None);

        let family = |weight: u16, oblique: bool| {
            find_names(FontSpec {
                family: Some("DejaVu Sans".into()),
                weight,
                oblique,
                ..FontSpec::default()
            })
        };
        assert_eq!(family(800, false), Some(names.full_name.clone()));
        assert_eq!(family(0, true), Some(oblique.names().full_name));
        let generic = FontSpec { family: Some("sans-serif".into()), ..FontSpec::default() };
        assert_eq!(find_names(generic), Some(regular_name));

        // not found: the error lists the fonts added
        let missing = FontSpec { name: Some("Helvetica".into()), ..FontSpec::default() };
        let error = find(&missing).unwrap_err().to_string();
        assert!(error.contains("DejaVu Sans Bold"), "{error}");
        clear();
        assert!(added().is_empty());
    }
}
