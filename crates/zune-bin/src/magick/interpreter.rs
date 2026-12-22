/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Runs ImageMagick style commands.
//!
//! Unlike the native zune command line, where every input is decoded first and
//! every operation applied to all of them, ImageMagick runs the command from left
//! to right: reading a file is a step like any other, operators apply to the
//! images read so far, and parentheses start a separate list of images.

use std::fs::File;
use std::io::{BufWriter, Cursor, Read, Write};
use std::path::Path;

use log::info;
use zune_core::bit_depth::{BitDepth, BitType};
use zune_core::colorspace::ColorSpace;
use zune_core::options::{DecoderOptions, EncoderOptions};
use zune_image::channel_mask::ChannelMask;
use zune_image::codecs::ImageFormat;
use zune_image::core_filters::colorspace::ColorspaceConv;
use zune_image::core_filters::depth::Depth;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::metadata::AlphaState;
use zune_image::traits::OperationsTrait;
use zune_imageprocs::auto_orient::AutoOrient;
use zune_imageprocs::average::AverageSequence;
use zune_imageprocs::blur::Blur;
use zune_imageprocs::color_matrix::ColorMatrix;
use zune_imageprocs::color_transform::IccTransform;
use zune_imageprocs::composite::{Composite, CompositeMethod};
use zune_imageprocs::crop::Crop;
use zune_imageprocs::draw::mvg::{self, Mvg};
use zune_imageprocs::draw::text::DrawText;
use zune_imageprocs::draw::{Affine, FloodFill, Paint, ReplaceColor, Style};
use zune_imageprocs::flip::{Flip, FlipDirection};
use zune_imageprocs::fx::Fx;
use zune_imageprocs::gamma::Gamma;
use zune_imageprocs::hald_clut::HaldClut;
use zune_imageprocs::hsv_adjust::HsvAdjust;
use zune_imageprocs::invert::Invert;
use zune_imageprocs::median::MedianBlur;
use zune_imageprocs::pad::{Pad, PadMethod};
use zune_imageprocs::premul_alpha::PremultiplyAlpha;
use zune_imageprocs::resize::{Resize, ResizeDimensions, ResizeMethod};
use zune_imageprocs::rotate::Rotate;
use zune_imageprocs::sharpen::Sharpen;
use zune_imageprocs::spatial::SpatialOps;
use zune_imageprocs::spatial_ops::SpatialOperations;
use zune_imageprocs::threshold::{Threshold, ThresholdMethod};
use zune_imageprocs::transfer_curve::{ConversionType, TransferCurve, TransferFunction};
use zune_imageprocs::transpose::Transpose;
use zune_imageprocs::trim::Trim;

use crate::cmd_parsers::operations::parse_geometry;
use crate::cmd_parsers::spec::{convolve_from_weights, parse_number_list};
use crate::magick::color::{parse_color, Rgba};
use crate::magick::geometry::{
    parse_index_list, parse_radius_sigma, parse_size, split_offset, Gravity,
};
use crate::magick::options::Token;

/// Settings persist from where they are given until changed
#[derive(Clone, Debug)]
struct Settings {
    background: Rgba,
    bordercolor: Rgba,
    /// Channels later operators may change, from `-channel`
    channel: ChannelMask,
    compose: CompositeMethod,
    /// From `-density`, `None` until it is given
    density: Option<f64>,
    /// What -draw and -annotate start with
    draw: mvg::Settings,
    filter: Option<ResizeMethod>,
    fuzz: f32,
    geometry: (i64, i64),
    gravity: Gravity,
    quality: Option<u8>,
    size: Option<(usize, usize)>,
    strip: bool,
    progressive: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            background: [1.0, 1.0, 1.0, 1.0],
            // #DFDFDF, ImageMagick's default
            bordercolor: [223.0 / 255.0, 223.0 / 255.0, 223.0 / 255.0, 1.0],
            channel: ChannelMask::ALL,
            compose: CompositeMethod::Over,
            density: None,
            draw: mvg::Settings::default(),
            filter: None,
            fuzz: 0.0,
            geometry: (0, 0),
            gravity: Gravity::NorthWest,
            quality: None,
            size: None,
            strip: false,
            progressive: false,
        }
    }
}

pub struct Interpreter {
    /// One list of images per level of parentheses
    stack: Vec<Vec<Image>>,
    settings: Settings,
    /// Whether anything was written by `-write`
    written: bool,
}

type Res<T = ()> = Result<T, String>;

fn exec(op: &dyn OperationsTrait, image: &mut Image) -> Res {
    op.execute(image).map_err(|e| format!("{}: {e}", op.name()))
}

/// Operators that only change the channels selected by `-channel`, as in
/// ImageMagick. The others (geometry, colorspace, alpha, borders, …) always act
/// on every channel.
const CHANNEL_OPERATORS: &[&str] = &[
    "negate",
    "blur",
    "gaussian-blur",
    "sharpen",
    "unsharp",
    "median",
    "statistic",
    "gamma",
    "threshold",
    "convolve",
    "normalize",
    "contrast-stretch",
    "sepia-tone",
    "evaluate",
    "fx",
    "color-matrix",
    "composite",
    "hald-clut",
];

/// ImageMagick 7's default channels: every channel, alpha included. Naming the
/// channels (rather than [`ChannelMask::ALL`], which leaves alpha alone in filters
/// like invert) makes those filters change alpha too, as ImageMagick 7 does.
fn every_channel() -> ChannelMask {
    // 5 named channels and 26 extra ones; all 32 bits would read as `ALL`
    (0..26).fold(ChannelMask::COLOR.union(ChannelMask::ALPHA), |mask, n| {
        mask.union(ChannelMask::extra(n))
    })
}

/// The channel mask `name` runs with
fn channel_mask_for(name: &str, settings: &Settings) -> ChannelMask {
    if !CHANNEL_OPERATORS.contains(&name) {
        ChannelMask::ALL
    } else if settings.channel.is_all() {
        every_channel()
    } else {
        settings.channel
    }
}

/// Parse a `-channel` value: names (`Red`, `RGBA`, `All`), letters (`RB`) or
/// numbers (`0,2`), optionally with `,sync`, which is accepted and ignored.
fn parse_channel(arg: &str) -> Res<ChannelMask> {
    let parts: Vec<&str> = arg
        .split(',')
        .map(str::trim)
        .filter(|p| !p.eq_ignore_ascii_case("sync"))
        .collect();
    if parts.is_empty() {
        // `-channel sync` alone keeps every channel
        return Ok(ChannelMask::ALL);
    }
    if parts.iter().all(|p| p.parse::<u32>().is_ok()) {
        return ChannelMask::parse(&parts.join(","));
    }
    let mut mask = ChannelMask::NONE;
    for part in parts {
        let part_mask = match part.to_ascii_lowercase().as_str() {
            "default" => ChannelMask::ALL,
            "opacity" | "matte" => ChannelMask::ALPHA,
            "index" => return Err("the index channel is not supported".to_string()),
            _ => ChannelMask::parse(part)?,
        };
        mask = mask.union(part_mask);
    }
    Ok(mask)
}

fn parse_f64(v: &str, what: &str) -> Res<f64> {
    v.trim()
        .parse::<f64>()
        .map_err(|_| format!("invalid {what} `{v}`"))
}

impl Interpreter {
    pub fn new() -> Interpreter {
        Interpreter {
            stack: vec![vec![]],
            settings: Settings::default(),
            written: false,
        }
    }

    /// Run a whole command. The last argument is the output, if it is a filename.
    pub fn run(mut self, mut tokens: Vec<Token>) -> Res {
        let output = match tokens.last() {
            Some(Token::File(f)) if tokens.len() > 1 => {
                let f = f.clone();
                tokens.pop();
                Some(f)
            }
            _ => None,
        };

        for token in tokens {
            self.step(token)?;
        }
        if self.stack.len() != 1 {
            return Err("unbalanced parenthesis, missing `)`".to_string());
        }
        match output {
            Some(out) => self.write(&out, &self.stack[0]),
            None if self.written => Ok(()),
            None => Err("missing an image filename to write to".to_string()),
        }
    }

    /// Run `mogrify`: apply `options` to each file on its own and write the result
    /// next to it (or into `dir`), replacing it unless `format` gives a new extension.
    pub fn run_mogrify(
        options: &[Token], files: &[String], format: Option<&str>, dir: Option<&str>,
    ) -> Res {
        if files.is_empty() {
            return Err("no files to mogrify".to_string());
        }
        for file in files {
            let mut interp = Interpreter::new();
            interp.step(Token::File(file.clone()))?;
            for option in options {
                interp.step(option.clone())?;
            }
            let path = Path::new(strip_format_prefix(file));
            let name = match format {
                Some(ext) => {
                    let stem = path.file_stem().and_then(|x| x.to_str()).unwrap_or("image");
                    format!("{stem}.{}", ext.trim_start_matches('.'))
                }
                None => path
                    .file_name()
                    .and_then(|x| x.to_str())
                    .ok_or_else(|| format!("invalid file name `{file}`"))?
                    .to_string(),
            };
            let out = match dir {
                Some(dir) => Path::new(dir).join(name),
                None => path.with_file_name(name),
            };
            interp.write(&out.to_string_lossy(), &interp.stack[0])?;
        }
        Ok(())
    }

    fn list(&mut self) -> &mut Vec<Image> {
        self.stack.last_mut().expect("stack is never empty")
    }

    fn step(&mut self, token: Token) -> Res {
        match token {
            Token::File(f) => {
                let image = self.read(&f)?;
                self.list().push(image);
                Ok(())
            }
            Token::Open => {
                self.stack.push(vec![]);
                Ok(())
            }
            Token::Close => {
                if self.stack.len() < 2 {
                    return Err("unbalanced parenthesis, unexpected `)`".to_string());
                }
                let inner = self.stack.pop().unwrap();
                self.list().extend(inner);
                Ok(())
            }
            Token::Option { name, plus, args } => {
                info!("{}{name} {}", if plus { '+' } else { '-' }, args.join(" "));
                self.option(name, plus, &args)
                    .map_err(|e| format!("{}{name}: {e}", if plus { '+' } else { '-' }))
            }
        }
    }

    fn option(&mut self, name: &str, plus: bool, args: &[String]) -> Res {
        let arg = args.first().map(String::as_str).unwrap_or_default();
        let s = &mut self.settings;
        let d = Settings::default();

        match name {
            // ---- settings ----
            "background" => s.background = if plus { d.background } else { parse_color(arg)? },
            "bordercolor" => {
                s.bordercolor = if plus { d.bordercolor } else { parse_color(arg)? };
                s.draw.border = s.bordercolor;
            }
            "channel" => s.channel = if plus { d.channel } else { parse_channel(arg)? },
            "compose" => s.compose = if plus { d.compose } else { parse_compose(arg)? },
            "fill" => {
                let paint = if plus {
                    d.draw.style.fill
                } else {
                    match parse_color(arg) {
                        Ok(color) => Paint::color(color),
                        // a file is used as a tile
                        Err(_) if Path::new(strip_format_prefix(arg)).is_file() => {
                            tile_paint(self.read(arg)?)?
                        }
                        Err(e) => return Err(e),
                    }
                };
                self.settings.draw.style.fill = paint;
            }
            "tile" => {
                let paint = if plus { d.draw.style.fill } else { tile_paint(self.read(arg)?)? };
                self.settings.draw.style.fill = paint;
            }
            "antialias" => {
                s.draw.style.antialias = !plus;
                s.draw.text.antialias = !plus;
            }
            "affine" => {
                s.draw.style.transform = if plus { Affine::IDENTITY } else { parse_affine(arg)? }
            }
            "filter" => s.filter = if plus { None } else { Some(parse_filter(arg)?) },
            "fuzz" => {
                s.fuzz = if plus { 0.0 } else { parse_quantum(arg, "fuzz")? as f32 };
                s.draw.fuzz = s.fuzz;
            }
            "size" => {
                s.size = if plus {
                    None
                } else {
                    let (size, _) = split_offset(arg)?;
                    let (w, h) = parse_size(size)?.resolve(0, 0);
                    if w == 0 || h == 0 {
                        return Err(format!("invalid size `{arg}`"));
                    }
                    Some((w, h))
                }
            }
            "gravity" => {
                s.gravity = if plus { d.gravity } else { Gravity::parse(arg)? };
                set_draw(&mut s.draw, "gravity", if plus { "none" } else { arg })?;
            }
            "geometry" => {
                s.geometry = if plus {
                    (0, 0)
                } else {
                    match split_offset(arg)? {
                        ("", Some(offset)) => offset,
                        ("", None) => (0, 0),
                        _ => return Err(format!("a size in `{arg}` is not supported, only an offset like +10+20; resize the overlay first")),
                    }
                }
            }
            "interlace" => {
                s.progressive = !plus
                    && match arg.to_lowercase().as_str() {
                        "none" | "undefined" => false,
                        "plane" | "line" | "jpeg" | "partition" => true,
                        _ => return Err(format!("unrecognized interlace type `{arg}`")),
                    }
            }
            "quality" => {
                s.quality = if plus {
                    None
                } else {
                    let q = parse_f64(arg, "quality")?;
                    Some(q.clamp(0.0, 100.0) as u8)
                }
            }
            "strip" => s.strip = true,
            "quiet" => log::set_max_level(log::LevelFilter::Error),
            "verbose" => {
                if !plus {
                    log::set_max_level(log::LevelFilter::Info)
                }
            }
            _ if DRAW_SETTINGS.iter().any(|(option, ..)| *option == name) => {
                for (_, keyword, default) in DRAW_SETTINGS.iter().filter(|(o, ..)| *o == name) {
                    set_draw(&mut s.draw, keyword, if plus { default } else { arg })?;
                }
                if name == "density" {
                    s.density = (!plus).then_some(s.draw.text.density);
                }
            }
            "define" | "units" | "respect-parentheses" | "repage" => {
                info!(
                    "ignoring {}{name}, it has no effect",
                    if plus { '+' } else { '-' }
                );
            }

            // ---- operators that can change the number of images ----
            "crop" => {
                let settings = self.settings.clone();
                let images = std::mem::take(self.list());
                if images.is_empty() {
                    return Err("no images defined".to_string());
                }
                let mut out = vec![];
                for image in images {
                    out.extend(crop(image, arg, &settings)?);
                }
                *self.list() = out;
            }

            // ---- sequence operators ----
            "append" | "smush" | "average" | "evaluate-sequence" | "composite" | "hald-clut"
            | "flatten" | "swap" | "delete" | "clone" | "duplicate" | "reverse" | "write" => {
                let mask = channel_mask_for(name, &self.settings);
                for image in self.list().iter_mut() {
                    image.set_channel_mask(mask);
                }
                self.sequence(name, plus, arg)?;
            }

            // ---- image operators ----
            _ => {
                if name == "thumbnail" {
                    s.strip = true;
                }
                let settings = self.settings.clone();
                let list = self.list();
                if list.is_empty() {
                    return Err(
                        "no images defined, give an input file before operators".to_string()
                    );
                }
                let mask = channel_mask_for(name, &settings);
                for image in list.iter_mut() {
                    image.set_channel_mask(mask);
                    operator(image, name, plus, arg, args, &settings)?;
                }
            }
        }
        Ok(())
    }

    fn sequence(&mut self, name: &str, plus: bool, arg: &str) -> Res {
        let settings = self.settings.clone();
        let parent_len = self.stack.len();

        // -clone copies from the list before the parenthesis
        if name == "clone" {
            let source = if parent_len > 1 { &self.stack[parent_len - 2] } else { &self.stack[0] };
            let indexes = if plus {
                vec![source.len().checked_sub(1).ok_or("no images to clone")?]
            } else {
                parse_index_list(arg, source.len())?
            };
            let clones: Vec<Image> = indexes.iter().map(|&i| source[i].clone()).collect();
            self.list().extend(clones);
            return Ok(());
        }
        if name == "write" {
            let images = self.list().clone();
            self.write(arg, &images)?;
            self.written = true;
            return Ok(());
        }

        let list = self.list();
        let need = |n: usize, list: &Vec<Image>| -> Res {
            if list.len() < n {
                Err(format!(
                    "needs at least {n} images, there are {}",
                    list.len()
                ))
            } else {
                Ok(())
            }
        };

        match name {
            "append" | "smush" => {
                need(1, list)?;
                let offset = if name == "smush" { parse_f64(arg, "offset")? as i64 } else { 0 };
                if list.len() > 1 {
                    join(list, !plus, offset, &settings)?;
                }
            }
            "average" | "evaluate-sequence" => {
                if name == "evaluate-sequence" && !arg.eq_ignore_ascii_case("mean") {
                    return Err(format!("operator `{arg}` is not supported, only Mean"));
                }
                need(1, list)?;
                if list.len() > 1 {
                    harmonize(list)?;
                    AverageSequence::new()
                        .execute_multiple(list)
                        .map_err(|e| e.to_string())?;
                }
            }
            "composite" => {
                need(2, list)?;
                if list.len() > 2 {
                    return Err("a third (mask) image is not supported, use parentheses to composite two images at a time".to_string());
                }
                let src = list.pop().unwrap();
                let dst = list.pop().unwrap();
                list.push(composite(dst, src, &settings)?);
            }
            "hald-clut" => {
                need(2, list)?;
                let clut = list.remove(1);
                let image = list.remove(0);
                let mut pair = vec![image, clut];
                // the clut and image need the same depth
                harmonize(&mut pair)?;
                HaldClut::new()
                    .execute_multiple(&mut pair)
                    .map_err(|e| e.to_string())?;
                list.insert(0, pair.pop().unwrap());
            }
            "swap" => {
                let (a, b) = if plus {
                    need(2, list)?;
                    (list.len() - 2, list.len() - 1)
                } else {
                    let idx = parse_index_list(arg, list.len())?;
                    match idx[..] {
                        [a, b] => (a, b),
                        _ => return Err(format!("expected two indexes like 0,1, got `{arg}`")),
                    }
                };
                list.swap(a, b);
            }
            "delete" => {
                let mut idx = if plus {
                    need(1, list)?;
                    vec![list.len() - 1]
                } else {
                    parse_index_list(arg, list.len())?
                };
                idx.sort_unstable();
                idx.dedup();
                for i in idx.into_iter().rev() {
                    list.remove(i);
                }
            }
            "duplicate" => {
                need(1, list)?;
                let (count, idx) = if plus {
                    (1, vec![list.len() - 1])
                } else {
                    let (count, indexes) = match arg.split_once(',') {
                        Some((c, i)) => (c, Some(i)),
                        None => (arg, None),
                    };
                    let count = parse_f64(count, "count")? as usize;
                    let idx = match indexes {
                        Some(i) => parse_index_list(i, list.len())?,
                        None => vec![list.len() - 1],
                    };
                    (count, idx)
                };
                for _ in 0..count {
                    for &i in &idx {
                        let copy = list[i].clone();
                        list.push(copy);
                    }
                }
            }
            "reverse" => list.reverse(),
            "flatten" => {
                need(1, list)?;
                let images = std::mem::take(list);
                list.push(flatten(images, &settings)?);
            }
            _ => unreachable!("sequence operator {name}"),
        }
        Ok(())
    }

    fn read(&self, spec: &str) -> Res<Image> {
        match mvg_path(spec) {
            Some(path) => read_mvg(path, &self.settings),
            None => read_image(spec, self.settings.size),
        }
    }

    fn write(&self, spec: &str, images: &[Image]) -> Res {
        if images.is_empty() {
            return Err(format!("no images to write to `{spec}`"));
        }
        let (format_name, path) = match spec.split_once(':') {
            Some((prefix, rest)) if is_format_prefix(prefix) && !rest.is_empty() => {
                (prefix.to_lowercase(), rest)
            }
            _ => {
                if spec == "-" {
                    return Err(
                        "give the output format when writing to standard output, e.g. png:-"
                            .to_string(),
                    );
                }
                let ext = Path::new(spec)
                    .extension()
                    .and_then(|e| e.to_str())
                    .ok_or_else(|| format!("cannot tell the format of `{spec}` without an extension, add one or a prefix like png:{spec}"))?;
                (ext.to_lowercase(), spec)
            }
        };
        if let Some(colorspace) = raw_colorspace(&format_name) {
            return write_raw(path, images, colorspace);
        }
        let format = ImageFormat::encoder_for_extension(&format_name)
            .filter(ImageFormat::has_encoder)
            .ok_or_else(|| format!("no encoder for the `{format_name}` format"))?;

        let mut options = EncoderOptions::default()
            .set_strip_metadata(self.settings.strip)
            .set_jpeg_encode_progressive(self.settings.progressive);
        match self.settings.quality {
            Some(q) => options = options.set_quality(q),
            // ImageMagick's default JPEG quality
            None if format == ImageFormat::JPEG => options = options.set_quality(92),
            None => {}
        }

        let paths: Vec<String> = if images.len() == 1 {
            vec![path.to_string()]
        } else if path == "-" {
            return Err("cannot write more than one image to standard output".to_string());
        } else {
            // like ImageMagick, out.png becomes out-0.png, out-1.png...
            let p = Path::new(path);
            let stem = p.file_stem().and_then(|x| x.to_str()).unwrap_or("image");
            let ext = p.extension().and_then(|x| x.to_str());
            (0..images.len())
                .map(|i| {
                    let name = match ext {
                        Some(ext) => format!("{stem}-{i}.{ext}"),
                        None => format!("{stem}-{i}"),
                    };
                    p.with_file_name(name).to_string_lossy().into_owned()
                })
                .collect()
        };

        for (image, path) in images.iter().zip(paths) {
            info!("writing {path} as {format:?}");
            let result = if path == "-" {
                let mut out = BufWriter::new(std::io::stdout().lock());
                format.encode(image, options, &mut out).map(|_| out.flush())
            } else {
                let file = File::create(&path)
                    .map_err(|e| format!("unable to open `{path}` for writing: {e}"))?;
                let mut out = BufWriter::new(file);
                format.encode(image, options, &mut out).map(|_| out.flush())
            };
            result
                .map_err(|e| format!("unable to write `{path}`: {e}"))?
                .map_err(|e| format!("unable to write `{path}`: {e}"))?;
        }
        Ok(())
    }
}

/// The `-density` that draws an MVG file at its own size
const MVG_DENSITY: f64 = 96.0;

/// Read a file, or make a solid color image of `size`
fn read_image(spec: &str, size: Option<(usize, usize)>) -> Res<Image> {
    // solid color images, e.g. -size 100x100 xc:red
    for prefix in ["xc:", "canvas:"] {
        if let Some(color) = spec.strip_prefix(prefix) {
            let color = if color.is_empty() { [1.0; 4] } else { parse_color(color)? };
            let (w, h) = size.unwrap_or((1, 1));
            return solid(w, h, color);
        }
    }
    let data = read_data(strip_format_prefix(spec))?;
    Image::read(Cursor::new(data), DecoderOptions::new_cmd())
        .map_err(|e| format!("unable to read image `{spec}`: {e}"))
}

/// The file of `mvg:file` or `file.mvg`. Drawings are text, so they can't be detected from
/// their contents like images.
fn mvg_path(spec: &str) -> Option<&str> {
    match spec.split_once(':') {
        Some((prefix, path)) if prefix.eq_ignore_ascii_case("mvg") && !path.is_empty() => {
            Some(path)
        }
        Some((prefix, _)) if is_format_prefix(prefix) || matches!(prefix, "xc" | "canvas") => None,
        _ => Path::new(spec).extension()?.eq_ignore_ascii_case("mvg").then_some(spec),
    }
}

/// Draw a file in ImageMagick's drawing language on a new image. The size is `-size` or the
/// view box in the file.
fn read_mvg(path: &str, settings: &Settings) -> Res<Image> {
    let source = String::from_utf8(read_data(path)?)
        .map_err(|_| format!("unable to read drawing `{path}`: it is not UTF-8 text"))?;
    // ImageMagick scales the whole drawing with -density, its text has no density of its own
    let scale = settings.density.unwrap_or(MVG_DENSITY) / MVG_DENSITY;
    let mut draw = settings.draw.clone();
    draw.text.density = 72.0;
    Mvg::new(source)
        .with_settings(draw)
        .render(settings.size, scale, settings.background)
        .map_err(|e| format!("unable to read drawing `{path}`: {e}"))
}

/// The contents of a file, or of standard input for `-`
fn read_data(path: &str) -> Res<Vec<u8>> {
    if path == "-" {
        let mut data = vec![];
        std::io::stdin()
            .read_to_end(&mut data)
            .map_err(|e| format!("cannot read standard input: {e}"))?;
        Ok(data)
    } else {
        if path.ends_with(']') && path.contains('[') && !Path::new(path).exists() {
            return Err(format!(
                "frame and size selection like `{path}` is not supported"
            ));
        }
        std::fs::read(path).map_err(|e| format!("unable to open image `{path}`: {e}"))
    }
}

/// `image`, repeated
fn tile_paint(image: Image) -> Res<Paint> {
    Paint::tile(&image).map_err(|e| e.to_string())
}

/// Options that are settings of the drawing language: the option, what the language calls
/// it, and its value for `+option`
const DRAW_SETTINGS: &[(&str, &str, &str)] = &[
    ("stroke", "stroke", "none"),
    ("strokewidth", "stroke-width", "1"),
    ("font", "font", "none"),
    ("family", "font-family", "none"),
    ("style", "font-style", "normal"),
    ("weight", "font-weight", "normal"),
    ("stretch", "font-stretch", "normal"),
    ("pointsize", "font-size", "12"),
    ("density", "density", "72"),
    ("undercolor", "text-undercolor", "none"),
    ("box", "text-undercolor", "none"),
    ("kerning", "kerning", "0"),
    ("interword-spacing", "word-spacing", "0"),
    ("interline-spacing", "interline-spacing", "0"),
    ("encoding", "encoding", "none"),
    ("direction", "direction", "undefined"),
];

fn set_draw(settings: &mut mvg::Settings, keyword: &str, value: &str) -> Res {
    settings.set(keyword, value).map_err(|e| e.to_string())
}

/// `sx,rx,ry,sy[,tx,ty]`
fn parse_affine(arg: &str) -> Res<Affine> {
    let values: Vec<f64> = parse_number_list(arg)?.into_iter().map(f64::from).collect();
    let (tx, ty) = match values[..] {
        [_, _, _, _] => (0.0, 0.0),
        [_, _, _, _, tx, ty] => (tx, ty),
        _ => return Err(format!("expected sx,rx,ry,sy[,tx,ty], got {} numbers", values.len())),
    };
    Ok(Affine { sx: values[0], rx: values[1], ry: values[2], sy: values[3], tx, ty })
}

const FORMAT_PREFIXES: &[&str] = &[
    "png", "jpg", "jpeg", "jxl", "qoi", "ppm", "pgm", "pbm", "pam", "pfm", "bmp", "hdr", "ff",
    "farbfeld", "psd", "gif", "heic", "heif", "webp", "tif", "tiff", "tga", "mvg",
];

/// Headerless pixel formats: the samples in this order, and nothing else
fn raw_colorspace(name: &str) -> Option<ColorSpace> {
    Some(match name {
        "rgb" => ColorSpace::RGB,
        "rgba" => ColorSpace::RGBA,
        "bgr" => ColorSpace::BGR,
        "bgra" => ColorSpace::BGRA,
        "gray" => ColorSpace::Luma,
        "graya" => ColorSpace::LumaA,
        _ => return None,
    })
}

/// Write headerless pixels. Several images follow each other in one file, as in
/// ImageMagick. 16 bit samples are in native byte order.
fn write_raw(path: &str, images: &[Image], colorspace: ColorSpace) -> Res {
    let mut data = vec![];
    for image in images {
        let mut image = image.clone();
        if colorspace.is_grayscale() {
            to_gray(&mut image)?;
        }
        convert(&mut image, colorspace)?;
        if image.depth() == BitDepth::Sixteen {
            for frame in image.flatten_to_u16() {
                data.extend(frame.iter().flat_map(|v| v.to_ne_bytes()));
            }
        } else {
            data.extend(image.flatten_to_u8().into_iter().flatten());
        }
    }
    let result = if path == "-" {
        std::io::stdout().lock().write_all(&data)
    } else {
        std::fs::write(path, &data)
    };
    result.map_err(|e| format!("unable to write `{path}`: {e}"))
}

fn is_format_prefix(prefix: &str) -> bool {
    let prefix = prefix.to_lowercase();
    FORMAT_PREFIXES.contains(&prefix.as_str()) || raw_colorspace(&prefix).is_some()
}

/// `png:file` → `file`. The format is detected from the contents when reading.
fn strip_format_prefix(spec: &str) -> &str {
    match spec.split_once(':') {
        Some((prefix, rest)) if is_format_prefix(prefix) && !rest.is_empty() => rest,
        _ => spec,
    }
}

/// ImageMagick's sepia toning: each channel is a shifted copy of the intensity,
/// with red brightest and blue darkest, controlled by `threshold`
fn sepia_tone(image: &mut Image, threshold: f32) -> Res {
    let t = threshold.clamp(0.0, 1.0);
    let alpha = image.colorspace().has_alpha();
    convert(
        image,
        if alpha { ColorSpace::RGBA } else { ColorSpace::RGB },
    )?;
    // every color channel becomes the intensity
    exec(&ColorMatrix::grayscale(1.0), image)?;
    // max(a, b) written with abs, values are clamped to 0..1 by fx
    let max = |a: String, b: f32| format!("(({a}) + {b} + abs(({a}) - {b})) / 2");
    exec(&Fx::new(format!("r: r + {}", 1.0 - t)), image)?;
    exec(
        &Fx::new(format!(
            "g: {}",
            max(format!("g + {}", 1.0 - 7.0 * t / 6.0), t / 7.0)
        )),
        image,
    )?;
    exec(
        &Fx::new(format!("b: {}", max(format!("b - {}", t / 6.0), t / 7.0))),
        image,
    )?;
    // ImageMagick normalizes the result
    stretch(image, 0.02, 0.01)
}

/// Intensity (Rec. 709 luma, `0.0` to `1.0`) of every pixel of the first frame
fn intensities(image: &Image) -> Res<Vec<f32>> {
    let mut copy = image.clone();
    if copy.depth() != BitDepth::Float32 {
        copy.convert_depth(BitDepth::Float32)
            .map_err(|e| e.to_string())?;
    }
    let cs = copy.colorspace();
    let (r, g, b) = match cs {
        ColorSpace::RGB | ColorSpace::RGBA => (0, 1, 2),
        ColorSpace::BGR | ColorSpace::BGRA => (2, 1, 0),
        ColorSpace::ARGB => (1, 2, 3),
        ColorSpace::Luma | ColorSpace::LumaA => (0, 0, 0),
        _ => {
            copy.convert_color(ColorSpace::RGB)
                .map_err(|e| e.to_string())?;
            (0, 1, 2)
        }
    };
    let channels = copy.channels_ref(false);
    let get = |i: usize| {
        channels[i]
            .reinterpret_as::<f32>()
            .map_err(|e| format!("{e:?}"))
    };
    let (r, g, b) = (get(r)?, get(g)?, get(b)?);
    Ok(r.iter()
        .zip(g)
        .zip(b)
        .map(|((r, g), b)| 0.2126 * r + 0.7152 * g + 0.0722 * b)
        .collect())
}

/// Stretch the color channels so the darkest `black` fraction of pixels becomes
/// black and the brightest `white` fraction white, as ImageMagick's
/// `-contrast-stretch` does: the points come from the intensity, and every channel
/// is stretched the same way.
fn stretch(image: &mut Image, black: f64, white: f64) -> Res {
    let mut values = intensities(image)?;
    let n = values.len();
    if n == 0 {
        return Ok(());
    }
    let lo_idx = ((black.clamp(0.0, 1.0) * n as f64) as usize).min(n - 1);
    let hi_idx = (n - 1)
        .saturating_sub((white.clamp(0.0, 1.0) * n as f64) as usize)
        .max(lo_idx);
    let (_, lo, _) = values.select_nth_unstable_by(lo_idx, f32::total_cmp);
    let lo = *lo;
    let (_, hi, _) = values.select_nth_unstable_by(hi_idx, f32::total_cmp);
    let hi = *hi;
    if hi - lo <= f32::EPSILON {
        return Ok(());
    }
    exec(&Fx::new(format!("(val - {lo}) / {}", hi - lo)), image)
}

/// `black[%][xwhite[%]]`: fractions of pixels, or pixel counts without %
fn parse_stretch_points(arg: &str, pixels: usize) -> Res<(f64, f64)> {
    let fraction = |v: &str| -> Res<f64> {
        match v.trim().strip_suffix('%') {
            Some(p) => Ok(parse_f64(p, "percentage")? / 100.0),
            None => Ok(parse_f64(v, "pixel count")? / pixels.max(1) as f64),
        }
    };
    match arg.split_once(['x', 'X', ',']) {
        Some((b, w)) => Ok((fraction(b)?, fraction(w)?)),
        // like ImageMagick, a single value is used for both ends
        None => {
            let b = fraction(arg)?;
            Ok((b, b))
        }
    }
}

/// A value in ImageMagick's quantum range: a percentage, or a raw 16 bit value as
/// in the default Q16 build. Returns a normalized value.
fn parse_quantum(v: &str, what: &str) -> Res<f64> {
    match v.trim().strip_suffix('%') {
        Some(p) => Ok(parse_f64(p, what)? / 100.0),
        None => Ok(parse_f64(v, what)? / 65535.0),
    }
}

/// A `w` x `h` image of one color, RGBA if the color is not opaque, otherwise RGB
fn solid(w: usize, h: usize, color: Rgba) -> Res<Image> {
    let mut image = Image::fill(0_u8, ColorSpace::RGBA, w, h);
    let mut m = [[0.0_f32; 5]; 4];
    for (row, value) in m.iter_mut().zip(color) {
        row[4] = value;
    }
    exec(&ColorMatrix::new(m), &mut image)?;
    if color[3] >= 1.0 {
        convert(&mut image, ColorSpace::RGB)?;
    }
    Ok(image)
}

/// Composite all images, in order, over a canvas of the background color the size
/// of the first image
fn flatten(images: Vec<Image>, settings: &Settings) -> Res<Image> {
    let (w, h) = images[0].dimensions();
    let mut canvas = solid(w, h, settings.background)?;
    let opaque = settings.background[3] >= 1.0;
    for image in images {
        let mut pair = vec![canvas, image];
        harmonize(&mut pair)?;
        Composite::new(settings.compose, (0, 0))
            .execute_multiple(&mut pair)
            .map_err(|e| e.to_string())?;
        canvas = pair.pop().unwrap();
    }
    if opaque && canvas.colorspace().has_alpha() {
        let to = with_alpha(canvas.colorspace(), false)?;
        convert(&mut canvas, to)?;
    }
    Ok(canvas)
}

fn parse_compose(s: &str) -> Res<CompositeMethod> {
    s.parse().map_err(|e: ImageErrors| e.to_string())
}

fn parse_filter(s: &str) -> Res<ResizeMethod> {
    Ok(match s.to_lowercase().as_str() {
        "lanczos" | "lanczos3" => ResizeMethod::Lanczos3,
        "lanczos2" => ResizeMethod::Lanczos2,
        "mitchell" => ResizeMethod::Mitchell,
        "catrom" | "catmullrom" => ResizeMethod::CatmullRom,
        "cubic" | "spline" => ResizeMethod::BSpline,
        "hermite" => ResizeMethod::Hermite,
        "sinc" => ResizeMethod::Sinc,
        "triangle" | "bilinear" => ResizeMethod::Bilinear,
        _ => return Err(format!("filter `{s}` is not supported")),
    })
}

/// Whether resizing to `dims` makes the image bigger
fn enlarges(image: &Image, dims: ResizeDimensions) -> bool {
    let (w, h) = image.dimensions();
    match dims {
        ResizeDimensions::Percentage(x, y) => x > 100 || y > 100,
        ResizeDimensions::WidthOnly(x) => x > w,
        ResizeDimensions::HeightOnly(y) => y > h,
        ResizeDimensions::Area(a) => a > w * h,
        ResizeDimensions::FitWithin(x, y)
        | ResizeDimensions::ShrinkToFit(x, y)
        | ResizeDimensions::EnlargeToFit(x, y) => x > w && y > h,
        ResizeDimensions::Exact(x, y) | ResizeDimensions::Fill(x, y) => x > w || y > h,
        // dimensions added later: compare the size they resize to
        other => {
            let (nw, nh) = other.output_dimensions(image);
            nw > w || nh > h
        }
    }
}

/// The colorspace with an alpha channel added or removed
fn with_alpha(cs: ColorSpace, alpha: bool) -> Res<ColorSpace> {
    use ColorSpace::*;
    Ok(match (cs, alpha) {
        (RGB | RGBA, true) => RGBA,
        (BGR | BGRA, true) => BGRA,
        (ARGB, true) => ARGB,
        (Luma | LumaA, true) => LumaA,
        (RGB | RGBA | ARGB, false) => RGB,
        (BGR | BGRA, false) => BGR,
        (Luma | LumaA, false) => Luma,
        (cs, false) if !cs.has_alpha() => cs,
        (cs, _) => return Err(format!("cannot change the alpha channel of a {cs:?} image")),
    })
}

fn convert(image: &mut Image, to: ColorSpace) -> Res {
    if image.colorspace() != to {
        exec(&ColorspaceConv::new(to), image)?;
    }
    Ok(())
}

/// Convert to grayscale using Rec. 709 luma weights, as ImageMagick does
/// Copy the gray channel of a `LumaA` image over its alpha
fn copy_gray_to_alpha(image: &mut Image) {
    if image.colorspace() != ColorSpace::LumaA {
        return;
    }
    for frame in image.frames_mut() {
        let gray = frame.channels_ref(ColorSpace::LumaA, false)[0].clone();
        frame.set_channels(vec![gray.clone(), gray]);
    }
}

fn to_gray(image: &mut Image) -> Res {
    if image.colorspace().is_grayscale() {
        return Ok(());
    }
    // the color matrix makes every channel the luma, so the conversion keeps it
    exec(&ColorMatrix::grayscale(1.0), image)?;
    let to = if image.colorspace().has_alpha() {
        ColorSpace::LumaA
    } else {
        ColorSpace::Luma
    };
    convert(image, to)
}

/// Make sure the image has an alpha channel if `color` is not opaque, so it can be
/// used to pad the image
fn prepare_for_fill(image: &mut Image, color: Rgba) -> Res {
    let cs = image.colorspace();
    if !matches!(
        cs,
        ColorSpace::RGB
            | ColorSpace::RGBA
            | ColorSpace::BGR
            | ColorSpace::BGRA
            | ColorSpace::ARGB
            | ColorSpace::Luma
            | ColorSpace::LumaA
    ) {
        convert(
            image,
            if cs.has_alpha() { ColorSpace::RGBA } else { ColorSpace::RGB },
        )?;
    }
    if color[3] < 1.0 && !image.colorspace().has_alpha() {
        let to = with_alpha(image.colorspace(), true)?;
        convert(image, to)?;
    }
    Ok(())
}

/// Run one of the drawing operations, which work on RGB and grayscale images
fn exec_draw(op: &dyn OperationsTrait, image: &mut Image) -> Res {
    if !op.supported_colorspaces().contains(&image.colorspace()) {
        let alpha = image.colorspace().has_alpha();
        convert(image, if alpha { ColorSpace::RGBA } else { ColorSpace::RGB })?;
    }
    op.execute(image).map_err(|e| e.to_string())
}

/// Bring images to a common colorspace and depth, so they can be combined
fn harmonize(images: &mut [Image]) -> Res {
    let alpha = images.iter().any(|x| x.colorspace().has_alpha());
    let gray = images.iter().all(|x| x.colorspace().is_grayscale());
    let target = match (gray, alpha) {
        (true, false) => ColorSpace::Luma,
        (true, true) => ColorSpace::LumaA,
        (false, false) => ColorSpace::RGB,
        (false, true) => ColorSpace::RGBA,
    };
    let depth = images
        .iter()
        .map(|x| x.depth())
        .max_by_key(|d| match d.bit_type() {
            BitType::U8 => 0,
            BitType::U16 => 1,
            _ => 2,
        })
        .unwrap_or(BitDepth::Eight);

    for image in images.iter_mut() {
        convert(image, target)?;
        if image.depth() != depth {
            exec(&Depth::new(depth), image)?;
        }
    }
    Ok(())
}

/// `-append`/`-smush`: join images top to bottom (`vertical`) or left to right,
/// with `offset` pixels between them (negative overlaps).
///
/// Like ImageMagick, uncovered areas are the background color and images are
/// aligned across the join by gravity. The first image is padded into a canvas of
/// the final size, and the others are copied to their positions.
fn join(list: &mut Vec<Image>, vertical: bool, offset: i64, settings: &Settings) -> Res {
    for image in list.iter_mut() {
        prepare_for_fill(image, settings.background)?;
    }
    harmonize(list)?;

    let along = |img: &Image| if vertical { img.dimensions().1 } else { img.width() };
    let across = |img: &Image| if vertical { img.width() } else { img.dimensions().1 };
    let cross = list.iter().map(across).max().unwrap_or(0);

    // position of each image along the join, and where it is placed across
    let mut cursor = 0_i64;
    let mut placed = vec![];
    for image in list.iter() {
        let start = cursor.max(0);
        let (w, h) = image.dimensions();
        let outer = if vertical { (cross, h) } else { (w, cross) };
        let (gx, gy) = settings.gravity.place(outer, (w, h), (0, 0));
        let pos = if vertical { (gx.max(0), start) } else { (start, gy.max(0)) };
        placed.push((pos.0 as usize, pos.1 as usize));
        cursor = start + along(image) as i64 + offset;
    }
    let total = list
        .iter()
        .zip(&placed)
        .map(|(img, &(x, y))| if vertical { y + along(img) } else { x + along(img) })
        .max()
        .unwrap_or(0);
    let (cw, ch) = if vertical { (cross, total) } else { (total, cross) };

    let mut images = std::mem::take(list).into_iter().zip(placed);
    let (mut canvas, (x, y)) = images.next().expect("at least one image");
    let (w, h) = canvas.dimensions();
    exec(
        &Pad::new_sides(x, y, cw - w - x, ch - h - y, PadMethod::Constant)
            .with_fill_rgba(settings.background),
        &mut canvas,
    )?;
    for (image, (x, y)) in images {
        let mut pair = vec![canvas, image];
        Composite::new(CompositeMethod::Src, (x, y))
            .execute_multiple(&mut pair)
            .map_err(|e| e.to_string())?;
        canvas = pair.pop().unwrap();
    }
    list.push(canvas);
    Ok(())
}

fn composite(dst: Image, mut src: Image, settings: &Settings) -> Res<Image> {
    let (x, y) = settings
        .gravity
        .place(dst.dimensions(), src.dimensions(), settings.geometry);

    // zune positions are unsigned, so cut away the part of the overlay that is
    // off the top or left of the destination
    if x < 0 || y < 0 {
        let (sw, sh) = src.dimensions();
        let (cx, cy) = ((-x).max(0) as usize, (-y).max(0) as usize);
        if cx >= sw || cy >= sh {
            return Ok(dst);
        }
        exec(&Crop::new(sw - cx, sh - cy, cx, cy), &mut src)?;
    }
    let (x, y) = (x.max(0) as usize, y.max(0) as usize);
    if x >= dst.width() || y >= dst.dimensions().1 {
        return Ok(dst);
    }
    let dst_colorspace = dst.colorspace();
    let mut pair = vec![dst, src];
    harmonize(&mut pair)?;
    Composite::new(settings.compose, (x, y))
        .execute_multiple(&mut pair)
        .map_err(|e| e.to_string())?;
    let mut out = pair.pop().unwrap();
    // the destination keeps its colorspace, alpha may have been added to combine them
    if !dst_colorspace.has_alpha() && out.colorspace().has_alpha() {
        let to = with_alpha(out.colorspace(), false)?;
        convert(&mut out, to)?;
    }
    Ok(out)
}

fn crop(mut image: Image, arg: &str, settings: &Settings) -> Res<Vec<Image>> {
    let (size, offset) = split_offset(arg)?;
    if size.ends_with('@') {
        return Err("tile counts like 2x2@ are not supported".to_string());
    }
    let (w, h) = image.dimensions();
    let (cw, ch) = if size.is_empty() { (w, h) } else { parse_size(size)?.resolve(w, h) };
    if cw == 0 || ch == 0 {
        return Err(format!("invalid crop geometry `{arg}`"));
    }

    // no offset: cut into tiles
    let Some(offset) = offset else {
        let mut tiles = vec![];
        for ty in (0..h).step_by(ch) {
            for tx in (0..w).step_by(cw) {
                let mut tile = image.clone();
                exec(
                    &Crop::new(cw.min(w - tx), ch.min(h - ty), tx, ty),
                    &mut tile,
                )?;
                tiles.push(tile);
            }
        }
        return Ok(tiles);
    };

    let (x, y) = settings.gravity.place((w, h), (cw, ch), offset);
    let x0 = x.max(0) as usize;
    let y0 = y.max(0) as usize;
    let x1 = (x + cw as i64).clamp(0, w as i64) as usize;
    let y1 = (y + ch as i64).clamp(0, h as i64) as usize;
    if x1 <= x0 || y1 <= y0 {
        return Err(format!("crop geometry `{arg}` does not contain the image"));
    }
    exec(&Crop::new(x1 - x0, y1 - y0, x0, y0), &mut image)?;
    Ok(vec![image])
}

/// Change canvas size, placing the image by gravity and filling with the background
fn extent(image: &mut Image, arg: &str, settings: &Settings) -> Res {
    let (size, offset) = split_offset(arg)?;
    let (w, h) = image.dimensions();
    let (ew, eh) = parse_size(size)?.resolve(w, h);
    if ew == 0 || eh == 0 {
        return Err(format!("invalid extent geometry `{arg}`"));
    }
    // the offset moves the canvas, so the image moves the opposite way
    let (ox, oy) = offset.unwrap_or((0, 0));
    let (px, py) = settings.gravity.place((ew, eh), (w, h), (0, 0));
    let (px, py) = (px - ox, py - oy);

    // in one dimension: image covers [p, p + len) of a canvas [0, canvas)
    let span = |p: i64, len: usize, canvas: usize| -> Option<(usize, usize, usize, usize)> {
        let start = p.max(0);
        let end = (p + len as i64).min(canvas as i64);
        if end <= start {
            return None;
        }
        let crop_start = (start - p) as usize;
        let visible = (end - start) as usize;
        let before = start as usize;
        let after = canvas - before - visible;
        Some((crop_start, visible, before, after))
    };
    let (Some((cx, vw, left, right)), Some((cy, vh, top, bottom))) =
        (span(px, w, ew), span(py, h, eh))
    else {
        return Err("the image would be entirely outside the new canvas".to_string());
    };

    if (vw, vh) != (w, h) {
        exec(&Crop::new(vw, vh, cx, cy), image)?;
    }
    if left + right + top + bottom > 0 {
        prepare_for_fill(image, settings.background)?;
        exec(
            &Pad::new_sides(left, top, right, bottom, PadMethod::Constant)
                .with_fill_rgba(settings.background),
            image,
        )?;
    }
    Ok(())
}

fn parse_color_matrix(arg: &str) -> Res<ColorMatrix> {
    // an optional "NxN:" prefix
    let numbers = match arg.split_once(':') {
        Some((_, rest)) => rest,
        None => arg,
    };
    let v = parse_number_list(numbers)?;
    let n = (v.len() as f64).sqrt() as usize;
    if n * n != v.len() || !(3..=6).contains(&n) {
        return Err(format!(
            "expected a 3x3, 4x4, 5x5 or 6x6 matrix, got {} values",
            v.len()
        ));
    }
    let at = |row: usize, col: usize| v[row * n + col];
    // ImageMagick's rows and columns are red, green, blue, black, alpha, offset
    let map = |i: usize| -> Option<usize> {
        match i {
            0..=2 => Some(i),
            3 => (n > 4).then_some(4), // alpha
            4 => (n > 5).then_some(5), // offset
            _ => None,
        }
    };
    let mut m = [[0f32; 5]; 4];
    for (row, out_row) in m.iter_mut().enumerate() {
        for (col, out) in out_row.iter_mut().enumerate() {
            *out = match (map(row), map(col)) {
                (Some(r), Some(c)) => at(r, c),
                // no alpha in the matrix, keep alpha as is
                _ if row == 3 && col == 3 => 1.0,
                _ => 0.0,
            };
        }
    }
    Ok(ColorMatrix::new(m))
}

/// Run an operator on one image
fn operator(
    image: &mut Image, name: &str, plus: bool, arg: &str, args: &[String], settings: &Settings,
) -> Res {
    let max_value = f64::from(image.depth().white_level());
    let max_value = if image.depth().bit_type() == BitType::F32 { 1.0 } else { max_value };

    match name {
        "resize" | "thumbnail" | "scale" | "sample" => {
            let (size, _) = split_offset(arg)?;
            let dims = parse_geometry(size)?;
            let method = if name == "scale" {
                ResizeMethod::Box
            } else if name == "sample" {
                ResizeMethod::Nearest
            } else {
                settings.filter.unwrap_or_else(|| {
                    // ImageMagick uses Mitchell when enlarging or with alpha, Lanczos otherwise
                    if enlarges(image, dims) || image.colorspace().has_alpha() {
                        ResizeMethod::Mitchell
                    } else {
                        ResizeMethod::Lanczos3
                    }
                })
            };
            exec(&Resize::new(dims, method), image)?;
        }
        "rotate" => {
            let (value, cond) = match arg.trim_end().chars().last() {
                Some(c @ ('<' | '>')) => (&arg.trim_end()[..arg.trim_end().len() - 1], Some(c)),
                _ => (arg, None),
            };
            let (w, h) = image.dimensions();
            let apply = match cond {
                Some('>') => w > h,
                Some('<') => w < h,
                _ => true,
            };
            if apply {
                let degrees = parse_f64(value, "degrees")?.rem_euclid(360.0) as f32;
                if degrees % 90.0 != 0.0 {
                    prepare_for_fill(image, settings.background)?;
                }
                exec(
                    &Rotate::new(degrees).with_background_rgba(settings.background),
                    image,
                )?;
            }
        }
        "flip" => exec(&Flip::new(FlipDirection::Vertical), image)?,
        "flop" => exec(&Flip::new(FlipDirection::Horizontal), image)?,
        "transpose" => exec(&Transpose::new(), image)?,
        "transverse" => {
            exec(&Transpose::new(), image)?;
            exec(&Flip::new(FlipDirection::Rotate180), image)?;
        }
        "auto-orient" => exec(&AutoOrient, image)?,
        "negate" => exec(&Invert::new(), image)?,
        "blur" | "gaussian-blur" => {
            let (_, sigma, _) = parse_radius_sigma(arg)?;
            let sigma = sigma.unwrap_or(1.0);
            if sigma > 0.0 {
                exec(&Blur::new(sigma as f32), image)?;
            }
        }
        "sharpen" | "unsharp" => {
            let (_, sigma, rest) = parse_radius_sigma(arg)?;
            let sigma = sigma.unwrap_or(1.0);
            let gain = rest.first().copied().unwrap_or(1.0);
            let threshold =
                if name == "unsharp" { rest.get(1).copied().unwrap_or(0.05) } else { 0.0 };
            let percentage = (gain * 100.0).round().clamp(0.0, 255.0) as u8;
            let threshold = (threshold * max_value).round().clamp(0.0, 65535.0) as u16;
            if sigma > 0.0 {
                exec(&Sharpen::new(sigma as f32, threshold, percentage), image)?;
            }
        }
        "median" | "statistic" => {
            let (kind, geometry) =
                if name == "median" { ("median", arg) } else { (arg, args[1].as_str()) };
            let (size, _) = split_offset(geometry)?;
            let (w, _) = parse_size(size)?.resolve(image.width(), image.dimensions().1);
            let radius = w / 2;
            if radius == 0 {
                return Ok(());
            }
            let op = match kind.to_lowercase().as_str() {
                "median" => return exec(&MedianBlur::new(radius), image),
                "mean" => SpatialOperations::Mean,
                "maximum" | "max" => SpatialOperations::Maximum,
                "minimum" | "min" => SpatialOperations::Minimum,
                "gradient" => SpatialOperations::Gradient,
                _ => return Err(format!("statistic `{kind}` is not supported")),
            };
            exec(&SpatialOps::new(radius, op), image)?;
        }
        "modulate" => {
            let mut v = [100.0_f64; 3];
            for (slot, part) in v.iter_mut().zip(arg.split(',')) {
                *slot = parse_f64(part, "percentage")?;
            }
            let [brightness, saturation, hue] = v;
            // 100 means no change, hue 0 or 200 is a half turn. ImageMagick turns
            // the opposite way to zune
            let degrees = ((100.0 - hue) * 1.8).rem_euclid(360.0) as f32;
            exec(
                &HsvAdjust::new(
                    degrees,
                    (saturation / 100.0) as f32,
                    (brightness / 100.0) as f32,
                ),
                image,
            )?;
        }
        "gamma" => {
            if arg.contains(',') {
                return Err("per channel gamma values are not supported".to_string());
            }
            let g = parse_f64(arg, "gamma")?;
            if g <= 0.0 {
                return Err(format!("invalid gamma `{arg}`"));
            }
            // ImageMagick's gamma lightens above 1, zune's darkens
            exec(&Gamma::new((1.0 / g) as f32), image)?;
        }
        "threshold" => {
            let t = match arg.trim().strip_suffix('%') {
                Some(p) => parse_f64(p, "threshold")? / 100.0,
                None => parse_f64(arg, "threshold")? / 65535.0,
            };
            // ImageMagick thresholds the unrounded intensity, giving a black and
            // white image, so work in floating point and convert back after.
            // With -channel, each selected channel is thresholded on its own.
            let depth = image.depth();
            if depth.bit_type() != BitType::F32 {
                exec(&Depth::new(BitDepth::Float32), image)?;
            }
            if settings.channel.is_all() {
                // ImageMagick 7 writes the thresholded intensity to every channel,
                // alpha included
                to_gray(image)?;
                let mask = image.set_channel_mask(ChannelMask::GRAY);
                exec(&Threshold::new(t as f32, ThresholdMethod::Binary), image)?;
                image.set_channel_mask(mask);
                copy_gray_to_alpha(image);
            } else {
                exec(&Threshold::new(t as f32, ThresholdMethod::Binary), image)?;
            }
            if image.depth() != depth {
                exec(&Depth::new(depth), image)?;
            }
        }
        "colorspace" | "type" | "grayscale" => {
            let alpha = image.colorspace().has_alpha();
            let value = if name == "grayscale" { "gray".to_string() } else { arg.to_lowercase() };
            let rgb = if alpha { ColorSpace::RGBA } else { ColorSpace::RGB };
            let linear = image.metadata().is_linear();
            let srgb = |conversion| TransferCurve::new(TransferFunction::Srgb, conversion);

            match (name, value.as_str()) {
                (_, "gray" | "grey" | "grayscale") => to_gray(image)?,
                ("type", "grayscalealpha" | "grayscalematte") => convert(image, ColorSpace::LumaA)?,
                ("type", "truecolor") => convert(image, ColorSpace::RGB)?,
                ("type", "truecoloralpha" | "truecolormatte") => convert(image, ColorSpace::RGBA)?,
                ("colorspace", "srgb") => {
                    convert(image, rgb)?;
                    if linear {
                        exec(&srgb(ConversionType::LinearToGamma), image)?;
                    }
                }
                // in ImageMagick, RGB is linear light
                ("colorspace", "rgb") => {
                    convert(image, rgb)?;
                    if !linear {
                        exec(&srgb(ConversionType::GammaToLinear), image)?;
                    }
                }
                ("colorspace", "cmyk") => convert(image, ColorSpace::CMYK)?,
                ("colorspace", "hsl") => convert(image, ColorSpace::HSL)?,
                ("colorspace", "hsv") => convert(image, ColorSpace::HSV)?,
                ("colorspace", "ycbcr") => convert(image, ColorSpace::YCbCr)?,
                _ => return Err(format!("{name} `{arg}` is not supported")),
            }
        }
        "alpha" => match arg.to_lowercase().as_str() {
            "on" | "set" | "activate" => {
                let to = with_alpha(image.colorspace(), true)?;
                convert(image, to)?;
            }
            "off" | "deactivate" => {
                let to = with_alpha(image.colorspace(), false)?;
                convert(image, to)?;
            }
            "remove" => {
                if image.colorspace().has_alpha() {
                    let flat = flatten(vec![image.clone()], settings)?;
                    *image = flat;
                }
            }
            "opaque" | "transparent" => {
                let to = with_alpha(image.colorspace(), true)?;
                convert(image, to)?;
                let value = if arg.eq_ignore_ascii_case("opaque") { 1.0 } else { 0.0 };
                let mut m = ColorMatrix::identity().matrix().to_owned();
                m[3] = [0.0, 0.0, 0.0, 0.0, value];
                exec(&ColorMatrix::new(m), image)?;
            }
            "extract" => {
                // every color channel becomes the alpha, then the alpha is dropped
                let mut m = [[0.0_f32; 5]; 4];
                for row in &mut m {
                    row[3] = 1.0;
                }
                exec(&ColorMatrix::new(m), image)?;
                convert(image, ColorSpace::Luma)?;
            }
            "associate" => exec(&PremultiplyAlpha::new(AlphaState::PreMultiplied), image)?,
            "disassociate" => exec(&PremultiplyAlpha::new(AlphaState::NonPreMultiplied), image)?,
            _ => return Err(format!("alpha type `{arg}` is not supported")),
        },
        "depth" => {
            if plus {
                return Ok(());
            }
            let depth = match arg.trim() {
                "8" => BitDepth::Eight,
                "16" => BitDepth::Sixteen,
                _ => return Err(format!("depth `{arg}` is not supported, use 8 or 16")),
            };
            if image.depth() != depth {
                exec(&Depth::new(depth), image)?;
            }
        }
        "border" => {
            let (size, _) = split_offset(arg)?;
            let (bw, bh) = parse_size(size)?.resolve(image.width(), image.dimensions().1);
            prepare_for_fill(image, settings.bordercolor)?;
            exec(
                &Pad::new(bw, bh, PadMethod::Constant).with_fill_rgba(settings.bordercolor),
                image,
            )?;
        }
        "draw" => {
            let script = match arg.strip_prefix('@') {
                Some(path) => std::fs::read_to_string(path)
                    .map_err(|e| format!("unable to read `{path}`: {e}"))?,
                None => arg.to_string(),
            };
            let mvg = Mvg::new(script).with_settings(settings.draw.clone());
            exec_draw(&mvg, image)?;
        }
        "annotate" => {
            let (angles, offset) = split_offset(arg)?;
            // one angle rotates, two also skew
            let (x, y) = match angles.split_once(['x', 'X']) {
                Some((x, y)) => (parse_f64(x, "angle")?, parse_f64(y, "angle")?),
                None if angles.is_empty() => (0.0, 0.0),
                None => (parse_f64(angles, "angle")?, parse_f64(angles, "angle")?),
            };
            let (dx, dy) = offset.unwrap_or((0, 0));
            // ImageMagick drops the space before the text
            let text = mvg::expand_escapes(&args[1], image.dimensions());
            let look = settings.draw.text.clone();
            let style = Style {
                transform: Affine::axis_rotation(x, y),
                ..settings.draw.style.clone()
            };
            let op = DrawText::new(text.trim_start(), (dx as f64, dy as f64), look);
            exec_draw(&op.with_style(style), image)?;
        }
        "opaque" | "transparent" => {
            // -opaque changes a color to -fill, -transparent makes it transparent.
            // + does it to every other color
            let color = parse_color(arg)?;
            let mut op = if name == "opaque" {
                ReplaceColor::new(color, settings.draw.style.fill.clone())
            } else {
                ReplaceColor::new(color, Paint::NONE).alpha_only()
            };
            if plus {
                op = op.inverted();
            }
            exec_draw(&op.with_fuzz(settings.fuzz), image)?;
        }
        "floodfill" => {
            // fills around the position with -fill: what has the given color, or with +
            // everything up to it
            let position = split_offset(arg)?
                .1
                .ok_or_else(|| format!("expected a position like +10+20, got `{arg}`"))?;
            let color = parse_color(&args[1])?;
            let op = FloodFill::new(position, settings.draw.style.fill.clone())
                .with_fuzz(settings.fuzz);
            exec_draw(&if plus { op.up_to(color) } else { op.of_color(color) }, image)?;
        }
        "extent" => extent(image, arg, settings)?,
        "convolve" => {
            let numbers = match arg.split_once(':') {
                Some((_, rest)) => rest,
                None => arg,
            };
            // ImageMagick normalizes the kernel so it sums to one
            let weights = parse_number_list(numbers)?;
            let sum: f32 = weights.iter().sum();
            let divisor = if sum.abs() > f32::EPSILON { sum } else { 1.0 };
            let kernel = convolve_from_weights(weights, divisor)?;
            exec(&kernel, image)?;
        }
        "color-matrix" => exec(&parse_color_matrix(arg)?, image)?,
        "trim" => exec(&Trim::new(settings.fuzz), image)?,
        "normalize" => stretch(image, 0.02, 0.01)?,
        "contrast-stretch" => {
            let (w, h) = image.dimensions();
            let (black, white) = parse_stretch_points(arg, w * h)?;
            stretch(image, black, white)?;
        }
        "sepia-tone" => sepia_tone(image, parse_quantum(arg, "threshold")? as f32)?,
        "evaluate" => {
            let op = arg.to_lowercase();
            let raw = args[1].trim();
            // values for add, subtract, set, min and max are in quantum units or %,
            // the others are plain numbers
            let v = match op.as_str() {
                "add" | "subtract" | "set" | "max" | "min" => parse_quantum(raw, "value")?,
                _ => match raw.strip_suffix('%') {
                    Some(p) => parse_f64(p, "value")? / 100.0,
                    None => parse_f64(raw, "value")?,
                },
            };
            let expr = match op.as_str() {
                "add" => format!("val + {v}"),
                "subtract" => format!("val - {v}"),
                "multiply" => format!("val * {v}"),
                "divide" => {
                    if v == 0.0 {
                        return Err("cannot divide by zero".to_string());
                    }
                    format!("val / {v}")
                }
                "pow" => format!("val ^ {v}"),
                "max" => format!("(val + {v} + abs(val - {v})) / 2"),
                "min" => format!("(val + {v} - abs(val - {v})) / 2"),
                "set" => format!("val * 0 + {v}"),
                _ => return Err(format!("evaluate operator `{arg}` is not supported")),
            };
            exec(&Fx::new(expr), image)?;
        }
        "profile" => {
            if plus {
                let what = arg.to_lowercase();
                if matches!(what.as_str(), "*" | "icc" | "icm") {
                    image.metadata_mut().remove_icc_chunk();
                }
                if matches!(what.as_str(), "*" | "exif") {
                    if let Some(exif) = image.metadata_mut().exif_mut() {
                        exif.clear();
                    }
                }
                return Ok(());
            }
            let icc =
                std::fs::read(arg).map_err(|e| format!("unable to open profile `{arg}`: {e}"))?;
            if image.metadata().icc_chunk().is_some() {
                exec(
                    &IccTransform::new(icc).map_err(|e| format!("`{arg}`: {e}"))?,
                    image,
                )?;
            } else {
                // like ImageMagick, the first profile of an image without one is assigned
                IccTransform::new(icc.clone()).map_err(|e| format!("`{arg}`: {e}"))?;
                image.metadata_mut().set_icc_chunk(icc);
            }
        }
        "fx" => {
            // `u` is ImageMagick's name for the current value
            let expr = replace_word(arg, "u", "val");
            exec(&Fx::new(expr), image)?;
        }
        _ => unreachable!("operator {name} is in the option table but not handled"),
    }
    Ok(())
}

/// Replace whole-word occurrences of `from` with `to`
fn replace_word(s: &str, from: &str, to: &str) -> String {
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let from: Vec<char> = from.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let matches = chars[i..].starts_with(&from)
            && (i == 0 || !is_ident(chars[i - 1]))
            && chars.get(i + from.len()).is_none_or(|&c| !is_ident(c));
        if matches {
            out.push_str(to);
            i += from.len();
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_names() {
        use super::parse_channel;
        use zune_image::channel_mask::ChannelMask as M;
        assert_eq!(parse_channel("R").unwrap(), M::RED);
        assert_eq!(parse_channel("Red").unwrap(), M::RED);
        assert_eq!(parse_channel("RB").unwrap(), M::RED.union(M::BLUE));
        assert_eq!(parse_channel("0,2").unwrap(), M::RED.union(M::BLUE));
        assert_eq!(parse_channel("RGB,sync").unwrap(), M::RGB);
        assert_eq!(parse_channel("Opacity").unwrap(), M::ALPHA);
        assert_eq!(parse_channel("All").unwrap(), M::ALL);
        assert_eq!(parse_channel("CMYK").unwrap(), M::COLOR);
        assert!(parse_channel("X").is_err());
        assert!(parse_channel("Index").is_err());
    }

    #[test]
    fn word_replace() {
        assert_eq!(replace_word("u*0.5", "u", "val"), "val*0.5");
        assert_eq!(replace_word("min(u,1)", "u", "val"), "min(val,1)");
        assert_eq!(replace_word("u.r + sum", "u", "val"), "u.r + sum");
    }

    #[test]
    fn color_matrix_layouts() {
        let m = parse_color_matrix("0 0 1 0 1 0 1 0 0").unwrap();
        assert_eq!(m.matrix()[0], [0., 0., 1., 0., 0.]);
        assert_eq!(m.matrix()[3], [0., 0., 0., 1., 0.]);

        // 6x6: rows R,G,B,K,A,offset; alpha row and offset column are used
        #[rustfmt::skip]
        let six = "-1 0 0 0 0 1
                    0 -1 0 0 0 1
                    0 0 -1 0 0 1
                    0 0 0 1 0 0
                    0 0 0 0 1 0
                    0 0 0 0 0 1";
        let m = parse_color_matrix(six).unwrap();
        assert_eq!(m.matrix()[0], [-1., 0., 0., 0., 1.]);
        assert_eq!(m.matrix()[3], [0., 0., 0., 1., 0.]);
        assert!(parse_color_matrix("1 2 3").is_err());
    }
}
