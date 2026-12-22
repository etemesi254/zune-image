/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Finds fonts for text: files, and installed fonts by name or by family and style.
//!
//! Files need the `std` feature, installed fonts the `system-fonts` feature.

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

/// Find and read a font. It is kept, so that the next time is fast.
///
/// # Errors
/// If there is no such font, or it can't be read
#[cfg(feature = "std")]
pub fn find(spec: &FontSpec) -> Result<Arc<Font>, ImageErrors> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock, PoisonError};

    static LOADED: OnceLock<Mutex<HashMap<FontSpec, Arc<Font>>>> = OnceLock::new();
    let loaded =
        || LOADED.get_or_init(Mutex::default).lock().unwrap_or_else(PoisonError::into_inner);

    if let Some(font) = loaded().get(spec) {
        return Ok(font.clone());
    }
    let font = Arc::new(load(spec)?);
    loaded().insert(spec.clone(), font.clone());
    Ok(font)
}

/// Finding fonts needs the `std` feature
///
/// # Errors
/// Always
#[cfg(not(feature = "std"))]
pub fn find(_spec: &FontSpec) -> Result<Arc<Font>, ImageErrors> {
    Err("no font was given, and there are no files to look for one without `std`".into())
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

    /// Letters and digits only, so that `DejaVu-Sans-Bold` and `DejaVu Sans Bold` are the same
    pub fn plain(name: &str) -> String {
        name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
    }

    /// The names a font goes by: its PostScript name, and the family with the style added
    fn full_names(face: &FaceInfo) -> impl Iterator<Item = String> + '_ {
        let weight = match face.weight.0 {
            ..=149 => "thin",
            150..=249 => "extralight",
            250..=349 => "light",
            350..=449 => "",
            450..=549 => "medium",
            550..=649 => "semibold",
            650..=749 => "bold",
            750..=849 => "extrabold",
            _ => "black",
        };
        let style = match face.style {
            Style::Normal => "",
            Style::Italic => "italic",
            Style::Oblique => "oblique",
        };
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
    use super::system::{installed, plain};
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
