/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! ImageMagick's percent escapes for `-format`, `-print`, `info:` and `identify`, such as
//! `%wx%h` and `%[fx:mean]`

use std::collections::HashSet;
use std::fmt::Write;

use zune_core::bit_depth::BitType;
use zune_core::colorspace::ColorSpace;
use zune_image::image::Image;

type Res<T = ()> = Result<T, String>;

/// Where an image came from, and what ImageMagick keeps with it
#[derive(Clone, Debug, Default)]
pub struct Info {
    /// The file name as given, without a format prefix, or a name like `xc:red`
    pub filename: String,
    /// The format, as ImageMagick names it: `PNG`, `XC`, ...
    pub magick: String,
    /// Bytes read from the file
    pub bytes: Option<u64>,
    /// Which image of its file this is
    pub scene: usize,
    /// From `-dispose`, `Undefined` if not given
    pub dispose: String,
    /// From `-delay`: the ticks as given
    pub delay: Option<usize>,
    /// Read from a file, not made like `xc:red`
    pub file: bool,
}

/// An image and where it came from
#[derive(Clone)]
pub struct Picture {
    pub image: Image,
    pub info: Info,
}

impl std::ops::Deref for Picture {
    type Target = Image;
    fn deref(&self) -> &Image {
        &self.image
    }
}

impl std::ops::DerefMut for Picture {
    fn deref_mut(&mut self) -> &mut Image {
        &mut self.image
    }
}

/// `value` as C's `%.*g` writes it
pub fn format_g(value: f64, precision: usize) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value > 0.0 { "inf" } else { "-inf" }.to_string();
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0" } else { "0" }.to_string();
    }
    let precision = precision.max(1);
    // the exponent after rounding to `precision` digits
    let scientific = format!("{:.*e}", precision - 1, value);
    let (mantissa, exponent) = scientific.split_once('e').unwrap_or((&scientific, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let trim = |s: &str| -> String {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s.to_string()
        }
    };
    if exponent < -4 || exponent >= precision as i32 {
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(mantissa), exponent.abs())
    } else {
        let decimals = (precision as i32 - 1 - exponent).max(0) as usize;
        trim(&format!("{value:.decimals$}"))
    }
}

/// A file size as ImageMagick writes it: bytes below a million, else with a unit
pub fn format_size(bytes: u64, binary: bool, precision: usize) -> String {
    if !format_g(bytes as f64, precision).contains("e+") {
        return format!("{bytes}B");
    }
    let (base, units): (f64, [&str; 9]) = if binary {
        (1024.0, ["", "Ki", "Mi", "Gi", "Ti", "Pi", "Ei", "Zi", "Yi"])
    } else {
        (1000.0, ["", "K", "M", "G", "T", "P", "E", "Z", "Y"])
    };
    let mut extent = bytes as f64;
    let mut unit = 0;
    while extent >= base && unit + 1 < units.len() {
        extent /= base;
        unit += 1;
    }
    format!("{}{}B", format_g(extent, precision), units[unit])
}

/// The largest value of a sample
fn white(image: &Image) -> f64 {
    match image.depth().bit_type() {
        BitType::U8 => 255.0,
        BitType::U16 => 65535.0,
        _ => 1.0,
    }
}

/// Every channel of the first frame as fractions, in the image's order
fn channels(image: &Image) -> Vec<Vec<f64>> {
    let colorspace = image.colorspace();
    let Some(frame) = image.frames_ref().first() else {
        return vec![];
    };
    let max = white(image);
    frame
        .channels_ref(colorspace, false)
        .iter()
        .map(|c| match image.depth().bit_type() {
            BitType::U8 => c
                .reinterpret_as::<u8>()
                .map(|v| v.iter().map(|&x| f64::from(x) / max).collect()),
            BitType::U16 => c
                .reinterpret_as::<u16>()
                .map(|v| v.iter().map(|&x| f64::from(x) / max).collect()),
            _ => c
                .reinterpret_as::<f32>()
                .map(|v| v.iter().map(|&x| f64::from(x)).collect()),
        })
        .map(|v| v.unwrap_or_default())
        .collect()
}

/// The channels as red, green, blue and alpha, gray repeated for gray images
fn rgba(image: &Image) -> Res<(Vec<Vec<f64>>, bool)> {
    let c = channels(image);
    let (order, alpha): (&[usize], Option<usize>) = match image.colorspace() {
        ColorSpace::Luma => (&[0, 0, 0], None),
        ColorSpace::LumaA => (&[0, 0, 0], Some(1)),
        ColorSpace::RGB => (&[0, 1, 2], None),
        ColorSpace::RGBA => (&[0, 1, 2], Some(3)),
        ColorSpace::BGR => (&[2, 1, 0], None),
        ColorSpace::BGRA => (&[2, 1, 0], Some(3)),
        ColorSpace::ARGB => (&[1, 2, 3], Some(0)),
        other => {
            return Err(format!(
                "{other:?} images are not supported here, convert them to RGB"
            ))
        }
    };
    let mut out: Vec<Vec<f64>> = order.iter().map(|&i| c[i].clone()).collect();
    if let Some(a) = alpha {
        out.push(c[a].clone());
    }
    Ok((out, alpha.is_some()))
}

/// Statistics of a list of values, as fractions
#[derive(Copy, Clone, Default)]
struct Stats {
    mean: f64,
    min: f64,
    max: f64,
    /// Of a sample, divided by n - 1
    deviation: f64,
    /// The lower one for an even number of values
    median: f64,
}

fn stats(values: &[f64]) -> Stats {
    let n = values.len();
    if n == 0 {
        return Stats::default();
    }
    let mean = values.iter().sum::<f64>() / n as f64;
    let variance = if n > 1 {
        values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1) as f64
    } else {
        0.0
    };
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    Stats {
        mean,
        min: sorted[0],
        max: sorted[n - 1],
        deviation: variance.sqrt(),
        median: sorted[(n - 1) / 2],
    }
}

/// What the escapes of one image need, worked out when first asked for
pub struct Context<'a> {
    pub picture: &'a Picture,
    /// The images of the list, for `u`, `v` and `%n`
    pub list: &'a [Picture],
    pub index: usize,
    pub precision: usize,
    /// Per channel: red, green, blue, then alpha if there is one
    channel_stats: Option<Vec<Stats>>,
    unique_colors: Option<usize>,
}

impl<'a> Context<'a> {
    pub fn new(list: &'a [Picture], index: usize, precision: usize) -> Context<'a> {
        Context {
            picture: &list[index],
            list,
            index,
            precision,
            channel_stats: None,
            unique_colors: None,
        }
    }

    fn image(&self) -> &Image {
        &self.picture.image
    }

    fn g(&self, value: f64) -> String {
        format_g(value, self.precision)
    }

    /// The statistics of each channel: red, green, blue, and alpha if there is one
    fn channel_stats(&mut self) -> Res<&[Stats]> {
        if self.channel_stats.is_none() {
            let channels = channels(self.image());
            let order: Vec<Vec<f64>> = match self.image().colorspace() {
                // gray counts once, as in ImageMagick
                ColorSpace::Luma | ColorSpace::LumaA => channels,
                _ => rgba(self.image())?.0,
            };
            self.channel_stats = Some(order.iter().map(|c| stats(c)).collect());
        }
        Ok(self.channel_stats.as_deref().unwrap_or_default())
    }

    /// The average over all channels, alpha included
    fn overall(&mut self, pick: fn(&Stats) -> f64) -> Res<f64> {
        let stats = self.channel_stats()?;
        Ok(stats.iter().map(pick).sum::<f64>() / stats.len().max(1) as f64)
    }

    fn min_max(&mut self, max: bool) -> Res<f64> {
        let stats = self.channel_stats()?;
        let values = stats.iter().map(|s| if max { s.max } else { s.min });
        Ok(if max {
            values.fold(f64::NEG_INFINITY, f64::max)
        } else {
            values.fold(f64::INFINITY, f64::min)
        })
    }

    fn unique_colors(&mut self) -> Res<usize> {
        if self.unique_colors.is_none() {
            let channels = channels(self.image());
            let n = channels.first().map_or(0, Vec::len);
            let colors: HashSet<Vec<u64>> = (0..n)
                .map(|i| channels.iter().map(|c| c[i].to_bits()).collect())
                .collect();
            self.unique_colors = Some(colors.len());
        }
        Ok(self.unique_colors.unwrap_or(0))
    }

    fn is_gray(&self) -> bool {
        self.image().colorspace().is_grayscale()
    }

    fn has_alpha(&self) -> bool {
        self.image().colorspace().has_alpha()
    }

    fn depth(&self) -> usize {
        match self.image().depth().bit_type() {
            BitType::U8 => 8,
            BitType::U16 => 16,
            _ => 32,
        }
    }

    /// The type ImageMagick would give: gray, black and white, or color
    fn kind(&mut self) -> Res<String> {
        let alpha = if self.has_alpha() { "Alpha" } else { "" };
        let gray = self.is_gray() || {
            let (c, _) = rgba(self.image())?;
            c[0] == c[1] && c[1] == c[2]
        };
        if !gray {
            // GIF has a palette, as ImageMagick's PseudoClass images
            let class = if self.palette() { "Palette" } else { "TrueColor" };
            return Ok(format!("{class}{alpha}"));
        }
        let values = &channels(self.image())[0];
        let bilevel = values.iter().all(|&v| v == 0.0 || v == 1.0);
        Ok(if bilevel && alpha.is_empty() {
            "Bilevel".to_string()
        } else {
            format!("Grayscale{alpha}")
        })
    }

    /// Whether ImageMagick would keep the image with a palette, as it does for GIF and gray
    /// images without alpha. That adds a channel in `%[channels]`.
    fn palette(&self) -> bool {
        self.picture.info.magick == "GIF" && !self.is_gray()
            || self.image().colorspace() == ColorSpace::Luma
    }

    fn colorspace_name(&self) -> &'static str {
        if self.is_gray() {
            "Gray"
        } else {
            "sRGB"
        }
    }

    /// In hundredths of a second, or the ticks of `-delay`
    fn delay(&self) -> usize {
        if let Some(ticks) = self.picture.info.delay {
            return ticks;
        }
        self.image().frames_ref().first().map_or(0, |f| {
            (f.numerator() as f64 * 100.0 / f.denominator().max(1) as f64).round() as usize
        })
    }

    /// The pixel at `x`, `y` (repeating the edges) as fractions: red, green, blue, alpha
    fn pixel(&self, image: &Image, x: f64, y: f64) -> Res<[f64; 4]> {
        let (w, h) = image.dimensions();
        if w == 0 || h == 0 {
            return Ok([0.0; 4]);
        }
        let x = (x.round().max(0.0) as usize).min(w - 1);
        let y = (y.round().max(0.0) as usize).min(h - 1);
        let (c, alpha) = rgba(image)?;
        let i = y * w + x;
        Ok([c[0][i], c[1][i], c[2][i], if alpha { c[3][i] } else { 1.0 }])
    }

    /// `%[pixel:...]`: a color as ImageMagick writes it, `srgb(255,0,0)`
    fn pixel_text(&self, color: [f64; 4]) -> String {
        let max = white(self.image()).max(255.0);
        let whole = color[..3].iter().all(|&v| {
            let level = v * 255.0;
            (level - level.round()).abs() < 1e-6 || max == 255.0
        });
        let value = |v: f64| {
            if whole {
                format!("{}", (v * 255.0).round())
            } else {
                format!("{}%", format_g(v * 100.0, self.precision))
            }
        };
        let alpha = self.has_alpha();
        let gray = color[0] == color[1] && color[1] == color[2];
        match (gray && !alpha, alpha) {
            (true, _) => format!("gray({})", value(color[0])),
            (_, false) => format!(
                "srgb({},{},{})",
                value(color[0]),
                value(color[1]),
                value(color[2])
            ),
            (_, true) => format!(
                "srgba({},{},{},{})",
                value(color[0]),
                value(color[1]),
                value(color[2]),
                format_g(color[3], self.precision)
            ),
        }
    }

    /// `%[hex:...]`: two hex digits for each channel, four for 16 bit images
    fn hex_text(&self, color: [f64; 4]) -> String {
        let sixteen = self.image().depth().bit_type() != BitType::U8;
        let count = if self.has_alpha() { 4 } else { 3 };
        let mut out = String::new();
        for v in &color[..count] {
            if sixteen {
                let _ = write!(out, "{:04X}", (v.clamp(0.0, 1.0) * 65535.0).round() as u32);
            } else {
                let _ = write!(out, "{:02X}", (v.clamp(0.0, 1.0) * 255.0).round() as u32);
            }
        }
        out
    }

    /// A one letter escape, or `None` if it is not one
    #[allow(clippy::too_many_lines)]
    fn letter(&mut self, letter: char) -> Res<Option<String>> {
        let info = &self.picture.info;
        let (w, h) = self.image().dimensions();
        let path = std::path::Path::new(&info.filename);
        let name =
            |p: Option<&std::ffi::OsStr>| p.and_then(|x| x.to_str()).unwrap_or("").to_string();
        let file = info.file;
        Ok(Some(match letter {
            'b' => format_size(info.bytes.unwrap_or(0), false, self.precision),
            'B' => info.bytes.unwrap_or(0).to_string(),
            'c' | 'l' => String::new(),
            'd' => {
                if file {
                    name(path.parent().map(|p| p.as_os_str()))
                } else {
                    String::new()
                }
            }
            'e' => {
                if file {
                    name(path.extension())
                } else {
                    String::new()
                }
            }
            'f' => {
                if file {
                    name(path.file_name())
                } else {
                    info.filename
                        .split_once(':')
                        .map_or(&*info.filename, |(_, n)| n)
                        .to_string()
                }
            }
            't' => {
                if file {
                    name(path.file_stem())
                } else {
                    info.filename
                        .split_once(':')
                        .map_or(&*info.filename, |(_, n)| n)
                        .to_string()
                }
            }
            'M' => info.filename.clone(),
            'i' => String::new(),
            'g' => format!("{w}x{h}+0+0"),
            'G' | 'P' => format!("{w}x{h}"),
            'w' | 'W' => w.to_string(),
            'h' | 'H' => h.to_string(),
            'X' | 'Y' => "+0".to_string(),
            'O' => "+0+0".to_string(),
            'k' => self.unique_colors()?.to_string(),
            'm' => info.magick.clone(),
            'n' | 'N' => self.list.len().to_string(),
            'p' | 's' => self.index.to_string(),
            'S' => "2147483647".to_string(),
            'q' => "16".to_string(),
            'z' => self.depth().to_string(),
            'r' => format!(
                "DirectClass {} {}",
                self.colorspace_name(),
                if self.has_alpha() { "Alpha" } else { "" }
            ),
            'x' | 'y' => "72".to_string(),
            'T' => self.delay().to_string(),
            'A' => if self.has_alpha() { "Blend" } else { "Undefined" }.to_string(),
            'D' => info.dispose.clone(),
            'U' => "Undefined".to_string(),
            'C' | 'Q' | 'o' | 'u' | '@' | '#' => {
                return Err(format!("the escape %{letter} is not supported"))
            }
            _ => return Ok(None),
        }))
    }

    /// A `%[name]` escape
    fn property(&mut self, name: &str) -> Res<String> {
        let lower = name.to_ascii_lowercase();
        if let Some(expression) = lower.strip_prefix("fx:") {
            let value = Fx::new(self, &name[3..]).evaluate()?;
            let _ = expression;
            return Ok(self.g(value));
        }
        for (prefix, hex) in [("pixel:", false), ("hex:", true)] {
            if lower.starts_with(prefix) {
                let color = Fx::new(self, &name[prefix.len()..]).color()?;
                return Ok(if hex { self.hex_text(color) } else { self.pixel_text(color) });
            }
        }
        let (w, h) = self.image().dimensions();
        let precision = self.precision;
        let quantum = move |v: f64| format_g(v * 65535.0, precision);
        let letter = |me: &mut Self, l: char| me.letter(l).map(Option::unwrap_or_default);
        Ok(match lower.as_str() {
            "width" => w.to_string(),
            "height" => h.to_string(),
            "depth" | "bit-depth" => self.depth().to_string(),
            "channels" => {
                let name = match (self.is_gray(), self.has_alpha()) {
                    (true, false) => "gray",
                    (true, true) => "graya",
                    (false, false) => "srgb",
                    (false, true) => "srgba",
                };
                let count =
                    self.image().colorspace().num_components() + usize::from(self.palette());
                format!("{name:<5} {count}.0")
            }
            "colorspace" => self.colorspace_name().to_string(),
            "type" => self.kind()?,
            "mean" => quantum(self.overall(|s| s.mean)?),
            "standard-deviation" => quantum(self.overall(|s| s.deviation)?),
            "median" => quantum(self.overall(|s| s.median)?),
            "min" | "minima" => quantum(self.min_max(false)?),
            "max" | "maxima" => quantum(self.min_max(true)?),
            "colors" | "unique" => self.unique_colors()?.to_string(),
            "basename" => letter(self, 't')?,
            "extension" => letter(self, 'e')?,
            "directory" => letter(self, 'd')?,
            "magick" => letter(self, 'm')?,
            "scene" => self.index.to_string(),
            "scenes" => self.list.len().to_string(),
            "page" => format!("{w}x{h}"),
            "opaque" => {
                let opaque = !self.has_alpha() || self.min_max_alpha()? >= 1.0;
                if opaque { "True" } else { "False" }.to_string()
            }
            "resolution.x" | "resolution.y" => "72".to_string(),
            "units" => "Undefined".to_string(),
            "size" => "0B".to_string(),
            "version" => format!("zune magick {}", env!("CARGO_PKG_VERSION")),
            _ => return Err(format!("the escape %[{name}] is not supported")),
        })
    }

    fn min_max_alpha(&mut self) -> Res<f64> {
        let stats = self.channel_stats()?;
        Ok(stats.last().map_or(1.0, |s| s.min))
    }

    /// Replace the escapes in `format`
    pub fn interpret(&mut self, format: &str) -> Res<String> {
        let mut out = String::new();
        let mut chars = format.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '\\' => match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some(other) => out.push(other),
                    None => out.push('\\'),
                },
                '%' => match chars.next() {
                    Some('%') => out.push('%'),
                    Some('[') => {
                        let mut name = String::new();
                        let mut depth = 1;
                        for c in chars.by_ref() {
                            depth += i32::from(c == '[') - i32::from(c == ']');
                            if depth == 0 {
                                break;
                            }
                            name.push(c);
                        }
                        if depth != 0 {
                            return Err(format!("`%[{name}` has no closing `]`"));
                        }
                        out.push_str(&self.property(&name)?);
                    }
                    Some(letter) => match self.letter(letter)? {
                        Some(value) => out.push_str(&value),
                        None => {
                            out.push('%');
                            out.push(letter);
                        }
                    },
                    None => out.push('%'),
                },
                _ => out.push(c),
            }
        }
        Ok(out)
    }

    /// What `identify` writes for the image, and with `with_type` what `info:` writes:
    /// `photo.png PNG 388x477 388x477+0+0 8-bit sRGB 331420B`
    pub fn identify_line(&mut self, with_type: bool) -> Res<String> {
        let kind = if with_type || self.is_gray() {
            format!("{} {}", self.kind()?, self.colorspace_name())
        } else {
            self.colorspace_name().to_string()
        };
        let info = &self.picture.info;
        let (w, h) = self.image().dimensions();
        let scene = if self.list.len() > 1 { format!("[{}]", info.scene) } else { String::new() };
        let mut line = format!(
            "{}{scene} {} {w}x{h} {w}x{h}+0+0 {}-bit {kind}",
            info.filename,
            info.magick,
            self.depth()
        );
        if let Some(bytes) = info.bytes {
            line.push(' ');
            line.push_str(&format_size(bytes, true, self.precision));
        }
        Ok(line)
    }
}

/// ImageMagick's expression language for one value, as in `%[fx:w/2]`
struct Fx<'c, 'a> {
    context: &'c mut Context<'a>,
    source: Vec<char>,
    at: usize,
}

impl<'c, 'a> Fx<'c, 'a> {
    fn new(context: &'c mut Context<'a>, source: &str) -> Fx<'c, 'a> {
        Fx {
            context,
            source: source.chars().collect(),
            at: 0,
        }
    }

    fn evaluate(&mut self) -> Res<f64> {
        let mut value = self.ternary()?;
        // `;` separates expressions, the last one is the value
        while self.eat(";") {
            if self.peek().is_none() {
                break;
            }
            value = self.ternary()?;
        }
        self.end()?;
        Ok(value)
    }

    /// A color, as in `%[pixel:p{0,0}]` or `%[pixel:u.p{1,2}]`
    fn color(&mut self) -> Res<[f64; 4]> {
        self.skip();
        let image = self.image_reference()?;
        self.skip();
        let (x, y) = if self.eat("p") { self.coordinates()? } else { (0.0, 0.0) };
        self.end()?;
        let image = &self.context.list[image].image;
        self.context.pixel(image, x, y)
    }

    fn end(&mut self) -> Res {
        self.skip();
        match self.peek() {
            None => Ok(()),
            Some(c) => Err(format!("unexpected `{c}` in `{}`", self.text())),
        }
    }

    fn text(&self) -> String {
        self.source.iter().collect()
    }

    fn peek(&self) -> Option<char> {
        self.source.get(self.at).copied()
    }

    fn skip(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.at += 1;
        }
    }

    /// Consume `token` if it is next
    fn eat(&mut self, token: &str) -> bool {
        self.skip();
        let chars: Vec<char> = token.chars().collect();
        if self.source[self.at..].starts_with(&chars) {
            self.at += chars.len();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, token: &str) -> Res {
        if self.eat(token) {
            Ok(())
        } else {
            Err(format!("expected `{token}` in `{}`", self.text()))
        }
    }

    fn ternary(&mut self) -> Res<f64> {
        let condition = self.or()?;
        if self.eat("?") {
            let yes = self.ternary()?;
            self.expect(":")?;
            let no = self.ternary()?;
            return Ok(if condition != 0.0 { yes } else { no });
        }
        Ok(condition)
    }

    fn or(&mut self) -> Res<f64> {
        let mut value = self.and()?;
        while self.eat("||") {
            let right = self.and()?;
            value = f64::from(value != 0.0 || right != 0.0);
        }
        Ok(value)
    }

    fn and(&mut self) -> Res<f64> {
        let mut value = self.equality()?;
        while self.eat("&&") {
            let right = self.equality()?;
            value = f64::from(value != 0.0 && right != 0.0);
        }
        Ok(value)
    }

    fn equality(&mut self) -> Res<f64> {
        let mut value = self.comparison()?;
        loop {
            if self.eat("==") {
                value = f64::from(value == self.comparison()?);
            } else if self.eat("!=") {
                value = f64::from(value != self.comparison()?);
            } else {
                return Ok(value);
            }
        }
    }

    fn comparison(&mut self) -> Res<f64> {
        let mut value = self.shift()?;
        loop {
            if self.eat("<=") {
                value = f64::from(value <= self.shift()?);
            } else if self.eat(">=") {
                value = f64::from(value >= self.shift()?);
            } else if self.peek_not("<<") && self.eat("<") {
                value = f64::from(value < self.shift()?);
            } else if self.peek_not(">>") && self.eat(">") {
                value = f64::from(value > self.shift()?);
            } else {
                return Ok(value);
            }
        }
    }

    fn peek_not(&mut self, token: &str) -> bool {
        self.skip();
        let chars: Vec<char> = token.chars().collect();
        !self.source[self.at..].starts_with(&chars)
    }

    fn shift(&mut self) -> Res<f64> {
        let mut value = self.sum()?;
        loop {
            if self.eat("<<") {
                value = ((value as i64) << (self.sum()? as i64).clamp(0, 63)) as f64;
            } else if self.eat(">>") {
                value = ((value as i64) >> (self.sum()? as i64).clamp(0, 63)) as f64;
            } else {
                return Ok(value);
            }
        }
    }

    fn sum(&mut self) -> Res<f64> {
        let mut value = self.product()?;
        loop {
            if self.eat("+") {
                value += self.product()?;
            } else if self.eat("-") {
                value -= self.product()?;
            } else {
                return Ok(value);
            }
        }
    }

    fn product(&mut self) -> Res<f64> {
        let mut value = self.unary()?;
        loop {
            if self.eat("*") {
                value *= self.unary()?;
            } else if self.eat("/") {
                value /= self.unary()?;
            } else if self.eat("%") {
                value %= self.unary()?;
            } else {
                return Ok(value);
            }
        }
    }

    /// Unary signs bind less tightly than `^`, so `-2^2` is -4
    fn unary(&mut self) -> Res<f64> {
        if self.eat("-") {
            return Ok(-self.unary()?);
        }
        if self.eat("+") {
            return self.unary();
        }
        if self.eat("!") {
            return Ok(f64::from(self.unary()? == 0.0));
        }
        self.power()
    }

    fn power(&mut self) -> Res<f64> {
        let base = self.primary()?;
        if self.eat("^") {
            let exponent = self.unary()?;
            return Ok(base.powf(exponent));
        }
        Ok(base)
    }

    fn primary(&mut self) -> Res<f64> {
        self.skip();
        match self.peek() {
            Some('(') => {
                self.at += 1;
                let value = self.ternary()?;
                self.expect(")")?;
                Ok(value)
            }
            Some(c) if c.is_ascii_digit() || c == '.' => self.number(),
            Some(c) if c.is_alphabetic() || c == '_' => self.name(),
            Some(c) => Err(format!("unexpected `{c}` in `{}`", self.text())),
            None => Err(format!("`{}` ends too early", self.text())),
        }
    }

    fn number(&mut self) -> Res<f64> {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
            self.at += 1;
        }
        // an exponent, as in 1e-7
        if self.peek().is_some_and(|c| c == 'e' || c == 'E') {
            let mark = self.at;
            self.at += 1;
            if self.peek().is_some_and(|c| c == '+' || c == '-') {
                self.at += 1;
            }
            if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.at += 1;
                }
            } else {
                self.at = mark;
            }
        }
        let text: String = self.source[start..self.at].iter().collect();
        let mut value: f64 = text
            .parse()
            .map_err(|_| format!("invalid number `{text}`"))?;
        // SI suffixes
        match self.peek() {
            Some(c @ ('k' | 'K' | 'M' | 'G'))
                if !self
                    .source
                    .get(self.at + 1)
                    .is_some_and(|c| c.is_alphanumeric()) =>
            {
                self.at += 1;
                value *= match c {
                    'M' => 1e6,
                    'G' => 1e9,
                    _ => 1e3,
                };
            }
            _ => {}
        }
        Ok(value)
    }

    fn identifier(&mut self) -> String {
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_alphanumeric() || c == '_') {
            self.at += 1;
        }
        self.source[start..self.at].iter().collect()
    }

    /// `u`, `v`, `s`, `u[2]`: an image of the list, `None` if the name isn't one
    fn image_reference(&mut self) -> Res<usize> {
        let mark = self.at;
        let name = self.identifier();
        let list = self.context.list.len();
        let index = match name.as_str() {
            "u" => {
                if self.eat("[") {
                    let n = self.ternary()?;
                    self.expect("]")?;
                    let n = n as i64;
                    let n = if n < 0 { n + list as i64 } else { n };
                    n.clamp(0, list as i64 - 1) as usize
                } else {
                    0
                }
            }
            "v" => 1.min(list - 1),
            "s" => self.context.index,
            _ => {
                self.at = mark;
                return Ok(self.context.index);
            }
        };
        if !self.eat(".") {
            // a name like `s` alone is not a reference
            self.at = mark;
            return Ok(self.context.index);
        }
        Ok(index)
    }

    /// `{x,y}` after `p`
    fn coordinates(&mut self) -> Res<(f64, f64)> {
        self.expect("{")?;
        let x = self.ternary()?;
        self.expect(",")?;
        let y = self.ternary()?;
        self.expect("}")?;
        Ok((x, y))
    }

    /// A channel of a color: `.r`, `.alpha`, ...
    fn channel_of(&mut self, color: [f64; 4]) -> Res<f64> {
        if !self.eat(".") {
            // the first channel, as ImageMagick gives for a pixel without a channel
            return Ok(color[0]);
        }
        let name = self.identifier();
        channel_value(&name, color).ok_or_else(|| format!("unknown channel `{name}`"))
    }

    #[allow(clippy::too_many_lines)]
    fn name(&mut self) -> Res<f64> {
        let image = self.image_reference()?;
        let mark = self.at;
        let name = self.identifier();
        let list = self.context.list;
        let picture_image = &list[image].image;
        let current = image == self.context.index;

        // a pixel, `p{x,y}` or `p[dx,dy]`
        if name == "p" {
            self.skip();
            if self.peek() == Some('{') {
                let (x, y) = self.coordinates()?;
                let color = self.context.pixel(picture_image, x, y)?;
                return self.channel_of(color);
            }
            if self.eat("[") {
                let dx = self.ternary()?;
                self.expect(",")?;
                let dy = self.ternary()?;
                self.expect("]")?;
                let color = self.context.pixel(picture_image, dx, dy)?;
                return self.channel_of(color);
            }
        }

        // a function
        self.skip();
        if self.peek() == Some('(') && function_arity(&name).is_some() {
            self.at += 1;
            let mut args = vec![];
            if !self.eat(")") {
                loop {
                    args.push(self.ternary()?);
                    if self.eat(")") {
                        break;
                    }
                    self.expect(",")?;
                }
            }
            return call(&name, &args);
        }

        // statistics, `mean`, `mean.r`
        let stat: Option<fn(&Stats) -> f64> = match name.as_str() {
            "mean" => Some(|s| s.mean),
            "minima" => Some(|s| s.min),
            "maxima" => Some(|s| s.max),
            "standard_deviation" => Some(|s| s.deviation),
            "median" => Some(|s| s.median),
            _ => None,
        };
        if let Some(pick) = stat {
            let channel = if self.eat(".") { Some(self.identifier()) } else { None };
            let mut other;
            let context: &mut Context = if current {
                self.context
            } else {
                other = Context::new(list, image, self.context.precision);
                &mut other
            };
            if let Some(channel) = channel {
                let stats = context.channel_stats()?.to_vec();
                let index = channel_index(&channel, stats.len())
                    .ok_or_else(|| format!("unknown channel `{channel}`"))?;
                return Ok(pick(&stats[index]));
            }
            return match name.as_str() {
                "minima" => context.min_max(false),
                "maxima" => context.min_max(true),
                _ => context.overall(pick),
            };
        }

        let (w, h) = picture_image.dimensions();
        let value = match name.as_str() {
            "w" => w as f64,
            "h" => h as f64,
            "n" => self.context.list.len() as f64,
            "t" => image as f64,
            "z" => match picture_image.depth().bit_type() {
                BitType::U8 => 8.0,
                BitType::U16 => 16.0,
                _ => 32.0,
            },
            "i" | "j" => 0.0,
            "page" => {
                self.expect(".")?;
                return match self.identifier().as_str() {
                    "width" => Ok(w as f64),
                    "height" => Ok(h as f64),
                    "x" | "y" => Ok(0.0),
                    other => Err(format!("unknown property `page.{other}`")),
                };
            }
            "resolution" | "printsize" => {
                self.expect(".")?;
                let axis = self.identifier();
                let size = if axis == "x" { w } else { h } as f64;
                return Ok(if name == "resolution" { 72.0 } else { size / 72.0 });
            }
            "QuantumRange" | "quantumrange" => 65535.0,
            "QuantumScale" | "quantumscale" => 1.0 / 65535.0,
            "Opaque" | "opaque" => 1.0,
            "Transparent" | "transparent" => 0.0,
            "Pi" | "pi" => std::f64::consts::PI,
            "e" | "E" => std::f64::consts::E,
            "phi" => (1.0 + 5.0_f64.sqrt()) / 2.0,
            "MaxRGB" => 65535.0,
            _ => {
                // a channel of the pixel at 0,0
                let color = self.context.pixel(picture_image, 0.0, 0.0)?;
                match name.as_str() {
                    "intensity" | "luma" | "lightness" => {
                        0.212_656 * color[0] + 0.715_158 * color[1] + 0.072_186 * color[2]
                    }
                    other => match channel_value(other, color) {
                        Some(v) => v,
                        None => {
                            self.at = mark;
                            return Err(format!("unknown name `{other}` in `{}`", self.text()));
                        }
                    },
                }
            }
        };
        Ok(value)
    }
}

/// The index of a channel name among red, green, blue and alpha, or gray
fn channel_index(name: &str, count: usize) -> Option<usize> {
    let index = match name {
        "r" | "red" | "c" | "cyan" | "gray" | "grey" => 0,
        "g" | "green" | "m" | "magenta" => 1,
        "b" | "blue" | "y" | "yellow" => 2,
        "a" | "alpha" | "o" | "opacity" => 3,
        _ => return None,
    };
    // gray images have gray and maybe alpha
    Some(if count <= 2 {
        if index == 3 {
            count - 1
        } else {
            0
        }
    } else {
        index.min(count - 1)
    })
}

fn channel_value(name: &str, color: [f64; 4]) -> Option<f64> {
    Some(match name {
        "r" | "red" | "c" | "cyan" | "gray" | "grey" => color[0],
        "g" | "green" | "m" | "magenta" => color[1],
        "b" | "blue" | "y" | "yellow" => color[2],
        "a" | "alpha" => color[3],
        "o" | "opacity" => 1.0 - color[3],
        "intensity" | "luma" => 0.212_656 * color[0] + 0.715_158 * color[1] + 0.072_186 * color[2],
        _ => return None,
    })
}

fn function_arity(name: &str) -> Option<usize> {
    Some(match name {
        "abs" | "acos" | "acosh" | "asin" | "asinh" | "atan" | "atanh" | "ceil" | "cos"
        | "cosh" | "exp" | "floor" | "int" | "isnan" | "ln" | "log" | "logtwo" | "not"
        | "round" | "sign" | "sin" | "sinc" | "sinh" | "sqrt" | "squish" | "tan" | "tanh"
        | "trunc" | "debug" | "gauss" => 1,
        "atan2" | "hypot" | "max" | "min" | "mod" | "pow" => 2,
        "clamp" => 1,
        _ => return None,
    })
}

fn call(name: &str, args: &[f64]) -> Res<f64> {
    let arity = function_arity(name).unwrap_or(0);
    if args.len() != arity {
        return Err(format!(
            "{name}() takes {arity} arguments, got {}",
            args.len()
        ));
    }
    let x = args[0];
    let y = args.get(1).copied().unwrap_or(0.0);
    Ok(match name {
        "abs" => x.abs(),
        "acos" => x.acos(),
        "acosh" => x.acosh(),
        "asin" => x.asin(),
        "asinh" => x.asinh(),
        "atan" => x.atan(),
        "atanh" => x.atanh(),
        "ceil" => x.ceil(),
        "cos" => x.cos(),
        "cosh" => x.cosh(),
        "exp" => x.exp(),
        "floor" => x.floor(),
        "int" | "trunc" => x.trunc(),
        "isnan" => f64::from(x.is_nan()),
        "ln" => x.ln(),
        "log" => x.log10(),
        "logtwo" => x.log2(),
        "not" => f64::from(x == 0.0),
        "round" => x.round(),
        "sign" => {
            if x < 0.0 {
                -1.0
            } else {
                1.0
            }
        }
        "sin" => x.sin(),
        "sinc" => {
            if x == 0.0 {
                1.0
            } else {
                (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x)
            }
        }
        "sinh" => x.sinh(),
        "sqrt" => x.sqrt(),
        "squish" => 1.0 / (1.0 + (-x).exp()),
        "tan" => x.tan(),
        "tanh" => x.tanh(),
        "debug" => x,
        "gauss" => (-x * x / 2.0).exp() / (2.0 * std::f64::consts::PI).sqrt(),
        "atan2" => x.atan2(y),
        "hypot" => x.hypot(y),
        "max" => x.max(y),
        "min" => x.min(y),
        "mod" => x % y,
        "pow" => x.powf(y),
        "clamp" => x.clamp(0.0, 1.0),
        _ => return Err(format!("unknown function `{name}`")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn like_printf_g() {
        for (value, expected) in [
            (0.0, "0"),
            (1.0, "1"),
            (0.333_333_33, "0.333333"),
            (15999.513, "15999.5"),
            (1e8, "1e+08"),
            (12_345_678.9, "1.23457e+07"),
            (1e-7, "1e-07"),
            (0.0001234, "0.0001234"),
            (-4.0, "-4"),
            (65535.0, "65535"),
            (2.5, "2.5"),
        ] {
            assert_eq!(format_g(value, 6), expected, "{value}");
        }
    }

    #[test]
    fn sizes() {
        assert_eq!(format_size(331_420, true, 6), "331420B");
        assert_eq!(format_size(8_655_155, true, 6), "8.2542MiB");
        assert_eq!(format_size(54_040_490, true, 6), "51.537MiB");
        assert_eq!(format_size(8_655_155, false, 6), "8.65516MB");
        assert_eq!(format_size(0, false, 6), "0B");
    }
}
