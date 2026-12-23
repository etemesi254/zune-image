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
use zune_imageprocs::affine::{AffineDistort, AffineTransform};
use zune_imageprocs::auto_orient::AutoOrient;
use zune_imageprocs::average::AverageSequence;
use zune_imageprocs::bilateral_blur::BilateralBlur;
use zune_imageprocs::bilateral_filter::BilateralFilter;
use zune_imageprocs::blend::Blend;
use zune_imageprocs::blur::Blur;
use zune_imageprocs::box_blur::BoxBlur;
use zune_imageprocs::brighten::Brighten;
use zune_imageprocs::color_matrix::ColorMatrix;
use zune_imageprocs::color_transform::{ColorProfiles, ColorTransform, IccTransform};
use zune_imageprocs::composite::{Composite, CompositeMethod};
use zune_imageprocs::contrast::Contrast;
use zune_imageprocs::crop::Crop;
use zune_imageprocs::despeckle::Despeckle;
use zune_imageprocs::draw::mvg::{self, Mvg};
use zune_imageprocs::draw::text::DrawText;
use zune_imageprocs::draw::{Affine, FloodFill, Paint, ReplaceColor, Style};
use zune_imageprocs::edge::{Edge, Emboss};
use zune_imageprocs::equalize::Equalize;
use zune_imageprocs::exposure::Exposure;
use zune_imageprocs::flip::{Flip, FlipDirection};
use zune_imageprocs::fx::Fx;
use zune_imageprocs::gamma::Gamma;
use zune_imageprocs::hald_clut::HaldClut;
use zune_imageprocs::hsv_adjust::HsvAdjust;
use zune_imageprocs::invert::Invert;
use zune_imageprocs::level::{AutoLevel, Level};
use zune_imageprocs::median::MedianBlur;
use zune_imageprocs::mirror::{Mirror, MirrorMode};
use zune_imageprocs::pad::{Pad, PadMethod};
use zune_imageprocs::premul_alpha::PremultiplyAlpha;
use zune_imageprocs::resize::{Resize, ResizeDimensions, ResizeMethod};
use zune_imageprocs::roll::Roll;
use zune_imageprocs::rotate::Rotate;
use zune_imageprocs::scharr::Scharr;
use zune_imageprocs::sharpen::Sharpen;
use zune_imageprocs::sobel::Sobel;
use zune_imageprocs::spatial::SpatialOps;
use zune_imageprocs::spatial_ops::SpatialOperations;
use zune_imageprocs::ssim::ssim;
use zune_imageprocs::splice::{Chop, Splice};
use zune_imageprocs::threshold::{Threshold, ThresholdMethod};
use zune_imageprocs::transfer_curve::{ConversionType, TransferCurve, TransferFunction};
use zune_imageprocs::transpose::Transpose;
use zune_imageprocs::trim::Trim;

use crate::cmd_parsers::operations::parse_geometry;
use crate::cmd_parsers::spec::{convolve_from_weights, parse_number_list};
use crate::magick::color::{parse_color, Rgba};
use crate::magick::format::{Context, Info, Picture};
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
    /// `-compose Blend`, which isn't a [`CompositeMethod`]
    blend: bool,
    /// What `-distort` fills the uncovered area with, from `-virtual-pixel`; `None`
    /// for `-background`
    virtual_pixel: Option<Rgba>,
    /// `-define compose:args=...`, for `-compose Blend`
    compose_args: Option<String>,
    /// From `-density`, `None` until it is given
    density: Option<f64>,
    /// `-delay`: ticks, ticks per second, and `<` or `>` to change only longer or shorter
    /// delays. For images read after it.
    delay: Option<(usize, usize, Option<char>)>,
    /// `-dispose`, for images read after it
    dispose: Option<String>,
    /// `-format`, for `info:`, `-identify` and `-print`
    format: Option<String>,
    /// `-loop`, for animations written
    loop_count: Option<u32>,
    /// `-precision`: significant digits of numbers in escapes
    precision: usize,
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
            blend: false,
            virtual_pixel: None,
            compose_args: None,
            density: None,
            delay: None,
            dispose: None,
            format: None,
            loop_count: None,
            precision: 6,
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
    stack: Vec<Vec<Picture>>,
    settings: Settings,
    /// Whether anything was written by `-write`
    written: bool,
    /// For `identify`, which writes less than `info:`
    pub identify: bool,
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
    "edge",
    "emboss",
    "equalize",
    "despeckle",
    "level",
    "auto-level",
    "bilateral-blur",
    "hald-clut",
    "brightness-contrast",
    "zune-bilateral",
    "zune-box-blur",
    "zune-brighten",
    "zune-contrast",
    "zune-exposure",
    "zune-sobel",
    "zune-scharr",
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

/// Exactly `count` numbers separated by commas
fn numbers(arg: &str, count: usize, what: &str) -> Res<Vec<f32>> {
    let n = parse_number_list(arg)?;
    if n.len() == count {
        Ok(n)
    } else {
        Err(format!("invalid argument `{arg}`, expected {what}"))
    }
}

/// The transform of `-distort method args` for an image of `size`
fn distortion(method: &str, args: &str, size: (usize, usize)) -> Res<AffineTransform> {
    let n: Vec<f32> = parse_number_list(args)?;
    let (w, h) = (size.0 as f32, size.1 as f32);
    match method.to_lowercase().as_str() {
        // sx,rx,ry,sy,tx,ty: x' = sx*x + ry*y + tx and y' = rx*x + sy*y + ty
        "affineprojection" => match n[..] {
            [sx, rx, ry, sy, tx, ty] => Ok(AffineTransform::new(sx, ry, rx, sy, tx, ty)),
            [sx, rx, ry, sy] => Ok(AffineTransform::new(sx, ry, rx, sy, 0.0, 0.0)),
            _ => Err(format!("AffineProjection needs 6 numbers, sx,rx,ry,sy,tx,ty, got `{args}`")),
        },
        // [x,y] [scale-x[,scale-y]] angle [new-x,new-y]
        "scalerotatetranslate" | "srt" => {
            let (x, y, sx, sy, angle, nx, ny) = match n[..] {
                [a] => (w / 2.0, h / 2.0, 1.0, 1.0, a, None, None),
                [s, a] => (w / 2.0, h / 2.0, s, s, a, None, None),
                [x, y, a] => (x, y, 1.0, 1.0, a, None, None),
                [x, y, s, a] => (x, y, s, s, a, None, None),
                [x, y, sx, sy, a] => (x, y, sx, sy, a, None, None),
                [x, y, s, a, nx, ny] => (x, y, s, s, a, Some(nx), Some(ny)),
                [x, y, sx, sy, a, nx, ny] => (x, y, sx, sy, a, Some(nx), Some(ny)),
                _ => return Err(format!("ScaleRotateTranslate needs 1 to 7 numbers, got `{args}`")),
            };
            if sx == 0.0 || sy == 0.0 {
                return Err("ScaleRotateTranslate can't scale by 0".to_string());
            }
            Ok(AffineTransform::translation(nx.unwrap_or(x), ny.unwrap_or(y))
                .then(&AffineTransform::rotation(angle))
                .then(&AffineTransform::scale(sx, sy))
                .then(&AffineTransform::translation(-x, -y)))
        }
        _ => Err(format!(
            "distort method `{method}` is not supported, only AffineProjection and ScaleRotateTranslate (SRT)"
        )),
    }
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
            identify: false,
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

    fn list(&mut self) -> &mut Vec<Picture> {
        self.stack.last_mut().expect("stack is never empty")
    }

    fn step(&mut self, token: Token) -> Res {
        match token {
            Token::File(f) => {
                let pictures = self.read(&f)?;
                self.list().extend(pictures);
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
            "compose" => {
                s.blend = !plus && arg.eq_ignore_ascii_case("blend");
                s.compose = if plus || s.blend { d.compose } else { parse_compose(arg)? };
            }
            "virtual-pixel" => {
                s.virtual_pixel = if plus {
                    None
                } else {
                    match arg.to_lowercase().as_str() {
                        "background" => None,
                        "transparent" => Some([0.0, 0.0, 0.0, 0.0]),
                        "black" => Some([0.0, 0.0, 0.0, 1.0]),
                        "white" => Some([1.0, 1.0, 1.0, 1.0]),
                        "gray" => Some([0.5, 0.5, 0.5, 1.0]),
                        _ => {
                            return Err(format!(
                                "-virtual-pixel {arg} is not supported, only Background, Transparent, Black, White and Gray"
                            ))
                        }
                    }
                };
            }
            "interpolate" => info!("ignoring -interpolate, -distort is always bilinear"),
            "define" => {
                let (key, value) = arg.split_once('=').unwrap_or((arg, ""));
                if key.trim().eq_ignore_ascii_case("compose:args") {
                    s.compose_args = (!plus).then(|| value.trim().to_string());
                } else {
                    info!("ignoring -define {key}, it has no effect");
                }
            }
            "fill" => {
                let paint = if plus {
                    d.draw.style.fill
                } else {
                    match parse_color(arg) {
                        Ok(color) => Paint::color(color),
                        // a file is used as a tile
                        Err(_) if Path::new(strip_format_prefix(arg)).is_file() => {
                            tile_paint(self.read_first(arg)?)?
                        }
                        Err(e) => return Err(e),
                    }
                };
                self.settings.draw.style.fill = paint;
            }
            "tile" => {
                let paint = if plus { d.draw.style.fill } else { tile_paint(self.read_first(arg)?)? };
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
            "format" => s.format = if plus { None } else { Some(arg.to_string()) },
            "precision" => {
                s.precision = if plus {
                    6
                } else {
                    let p = parse_f64(arg, "precision")?;
                    if !(0.0..=1e6).contains(&p) {
                        return Err(format!("invalid precision `{arg}`"));
                    }
                    (p as usize).clamp(1, 17)
                }
            }
            "delay" => s.delay = if plus { None } else { Some(parse_delay(arg)?) },
            "dispose" => s.dispose = if plus { None } else { Some(parse_dispose(arg)?.to_string()) },
            "loop" => {
                s.loop_count = if plus {
                    None
                } else {
                    let n = parse_f64(arg, "loop count")?;
                    if !(0.0..=f64::from(u32::MAX)).contains(&n) {
                        return Err(format!("invalid loop count `{arg}`"));
                    }
                    Some(n as u32)
                }
            }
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
            "units" | "respect-parentheses" | "repage" => {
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
                for Picture { image, info } in images {
                    let tiles = crop(image, arg, &settings)?;
                    out.extend(tiles.into_iter().map(|image| Picture { image, info: info.clone() }));
                }
                *self.list() = out;
            }

            // ---- sequence operators ----
            "append" | "smush" | "average" | "evaluate-sequence" | "composite" | "hald-clut"
            | "flatten" | "swap" | "delete" | "clone" | "duplicate" | "reverse" | "write" | "print"
            | "identify" | "coalesce" | "layers" => {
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
            let clones: Vec<Picture> = indexes.iter().map(|&i| source[i].clone()).collect();
            self.list().extend(clones);
            return Ok(());
        }
        if name == "write" {
            let images = self.list().clone();
            self.write(arg, &images)?;
            self.written = true;
            return Ok(());
        }
        if name == "print" {
            let list = &self.stack[parent_len - 1];
            if list.is_empty() {
                return Err("no images to print about".to_string());
            }
            print!("{}", Context::new(list, 0, settings.precision).interpret(arg)?);
            return Ok(());
        }
        if name == "identify" {
            let list = &self.stack[parent_len - 1];
            print!("{}", self.describe(list)?);
            return Ok(());
        }

        let list = self.list();
        let need = |n: usize, list: &Vec<Picture>| -> Res {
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
                    with_images(list, |list| join(list, !plus, offset, &settings))?;
                }
            }
            "average" | "evaluate-sequence" => {
                if name == "evaluate-sequence" && !arg.eq_ignore_ascii_case("mean") {
                    return Err(format!("operator `{arg}` is not supported, only Mean"));
                }
                need(1, list)?;
                if list.len() > 1 {
                    with_images(list, |list| {
                        harmonize(list)?;
                        AverageSequence::new().execute_multiple(list).map_err(|e| e.to_string())
                    })?;
                }
            }
            "composite" => {
                need(2, list)?;
                if list.len() > 2 {
                    return Err("a third (mask) image is not supported, use parentheses to composite two images at a time".to_string());
                }
                let src = list.pop().unwrap();
                let dst = list.pop().unwrap();
                let image = composite(dst.image, src.image, &settings)?;
                list.push(Picture { image, info: dst.info });
            }
            "hald-clut" => {
                need(2, list)?;
                let clut = list.remove(1).image;
                let Picture { image, info } = list.remove(0);
                let mut pair = vec![image, clut];
                // the clut and image need the same depth
                harmonize(&mut pair)?;
                HaldClut::new()
                    .execute_multiple(&mut pair)
                    .map_err(|e| e.to_string())?;
                list.insert(0, Picture { image: pair.pop().unwrap(), info });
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
            // frames are always whole, as zune decodes animations that way
            "coalesce" => coalesce(list),
            "layers" => match arg.to_ascii_lowercase().replace('-', "").as_str() {
                "coalesce" => coalesce(list),
                // the GIF encoder stores only what changes between frames
                "optimize" | "optimizeframe" | "optimizeplus" | "optimizetransparency" => {}
                "flatten" => {
                    need(1, list)?;
                    let pictures = std::mem::take(list);
                    let info = pictures[0].info.clone();
                    let image = flatten(pictures.into_iter().map(|p| p.image).collect(), &settings)?;
                    list.push(Picture { image, info });
                }
                _ => {
                    return Err(format!(
                        "`{arg}` is not supported, only Coalesce, Flatten and the Optimize methods"
                    ))
                }
            },
            "flatten" => {
                need(1, list)?;
                let pictures = std::mem::take(list);
                let info = pictures[0].info.clone();
                let image = flatten(pictures.into_iter().map(|p| p.image).collect(), &settings)?;
                list.push(Picture { image, info });
            }
            _ => unreachable!("sequence operator {name}"),
        }
        Ok(())
    }

    /// Read a file, or make an image. The frames of an animation are images of their own,
    /// as in ImageMagick.
    fn read(&self, spec: &str) -> Res<Vec<Picture>> {
        let (image, info) = match mvg_path(spec) {
            Some(path) => {
                let bytes = Some(std::fs::metadata(path).map_or(0, |m| m.len()));
                let info = Info {
                    filename: path.to_string(),
                    magick: "MVG".into(),
                    bytes,
                    file: true,
                    ..Info::default()
                };
                (read_mvg(path, &self.settings)?, info)
            }
            None => read_image(spec, self.settings.size)?,
        };
        let dispose = self.settings.dispose.clone().unwrap_or_else(|| "Undefined".to_string());
        let mut pictures: Vec<Picture> = if image.frames_ref().len() > 1 {
            let (w, h) = image.dimensions();
            image
                .frames_ref()
                .iter()
                .enumerate()
                .map(|(scene, frame)| {
                    let mut single =
                        Image::new_frames(vec![frame.clone()], image.depth(), w, h, image.colorspace());
                    *single.metadata_mut() = image.metadata().clone();
                    Picture { image: single, info: Info { scene, ..info.clone() } }
                })
                .collect()
        } else {
            let mut image = image;
            // a still image is shown without a delay
            if let Some(frame) = image.frames_mut().first_mut() {
                frame.set_duration(0, 100);
            }
            vec![Picture { image, info }]
        };
        // as ImageMagick, only the last frame has the size of the file
        let last = pictures.len() - 1;
        for picture in &mut pictures[..last] {
            picture.info.bytes = None;
        }
        for picture in &mut pictures {
            picture.info.dispose.clone_from(&dispose);
            if let Some((ticks, per_second, condition)) = self.settings.delay {
                if let Some(frame) = picture.image.frames_mut().first_mut() {
                    let current = frame.numerator() as f64 / frame.denominator().max(1) as f64;
                    let wanted = ticks as f64 / per_second.max(1) as f64;
                    let change = match condition {
                        Some('>') => current > wanted,
                        Some('<') => current < wanted,
                        _ => true,
                    };
                    if change {
                        frame.set_duration(ticks, per_second);
                        picture.info.delay = Some(ticks);
                    }
                }
            }
        }
        Ok(pictures)
    }

    /// The first image of a file, for -fill, -tile and `compare`
    pub fn read_first(&self, spec: &str) -> Res<Image> {
        Ok(self.read(spec)?.swap_remove(0).image)
    }

    /// The SSIM of two images of the same size, 1 when they are the same
    pub fn similarity(a: &Image, b: &Image) -> Res<f64> {
        if a.dimensions() != b.dimensions() {
            return Err(format!(
                "the images have different sizes, {}x{} and {}x{}",
                a.dimensions().0,
                a.dimensions().1,
                b.dimensions().0,
                b.dimensions().1
            ));
        }
        let mut pair = [a.clone(), b.clone()];
        harmonize(&mut pair)?;
        let (_, mean) = ssim(&pair[0], &pair[1]).map_err(|e| format!("SSIM: {e}"))?;
        Ok(f64::from(mean))
    }

    /// What `info:` and `-identify` write: `-format` for each image, or a line like
    /// `identify` writes
    fn describe(&self, images: &[Picture]) -> Res<String> {
        let mut out = String::new();
        for index in 0..images.len() {
            let mut context = Context::new(images, index, self.settings.precision);
            match &self.settings.format {
                Some(format) => out.push_str(&context.interpret(format)?),
                None => {
                    out.push_str(&context.identify_line(!self.identify)?);
                    out.push('\n');
                }
            }
        }
        Ok(out)
    }

    fn write(&self, spec: &str, images: &[Picture]) -> Res {
        if images.is_empty() {
            return Err(format!("no images to write to `{spec}`"));
        }
        let lower = spec.to_ascii_lowercase();
        if lower == "null:" {
            return Ok(());
        }
        if lower.starts_with("info:") {
            let text = self.describe(images)?;
            return match &spec[5..] {
                "" | "-" => {
                    print!("{text}");
                    Ok(())
                }
                path => std::fs::write(path, text).map_err(|e| format!("unable to write `{path}`: {e}")),
            };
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

        // a GIF holds all the images, as the frames of an animation
        let joined;
        let images: &[Picture] = if format == ImageFormat::GIF {
            joined = [animation(images, self.settings.loop_count)?];
            &joined
        } else {
            images
        };

        let paths: Vec<String> = if let Some(names) = numbered(path, images.len()) {
            names
        } else if images.len() == 1 {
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

/// Frames are always whole, so coalescing only changes how they are said to be disposed
fn coalesce(list: &mut [Picture]) {
    for picture in list {
        picture.info.dispose = "None".to_string();
    }
}

/// `ticks[xticks-per-second][<>]` of `-delay`
fn parse_delay(arg: &str) -> Res<(usize, usize, Option<char>)> {
    let arg = arg.trim();
    let (arg, condition) = match arg.strip_suffix(['<', '>']) {
        Some(rest) => (rest, arg.chars().last()),
        None => (arg, None),
    };
    let number = |v: &str, what| -> Res<usize> {
        let n = parse_f64(v, what)?;
        if !(0.0..=1e9).contains(&n) {
            return Err(format!("invalid {what} `{v}`"));
        }
        Ok(n.round() as usize)
    };
    let (ticks, per_second) = match arg.split_once(['x', 'X']) {
        Some((ticks, per_second)) => (number(ticks, "delay")?, number(per_second, "ticks per second")?.max(1)),
        None => (number(arg, "delay")?, 100),
    };
    Ok((ticks, per_second, condition))
}

/// A `-dispose` method, by name or number
fn parse_dispose(arg: &str) -> Res<&'static str> {
    Ok(match arg.trim().to_ascii_lowercase().as_str() {
        "undefined" | "0" => "Undefined",
        "none" | "1" => "None",
        "background" | "2" => "Background",
        "previous" | "3" => "Previous",
        _ => return Err(format!("unrecognized dispose method `{arg}`")),
    })
}

/// The file names for `out%d.png` or `out%03d.png`, one for each image, numbered from 0.
/// `None` without such a number.
fn numbered(path: &str, count: usize) -> Option<Vec<String>> {
    let start = path.find('%')?;
    let rest = &path[start + 1..];
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    if !rest[digits..].starts_with('d') {
        return None;
    }
    let width: usize = rest[..digits].parse().unwrap_or(0).min(20);
    let (before, after) = (&path[..start], &rest[digits + 1..]);
    Some((0..count).map(|i| format!("{before}{i:0width$}{after}")).collect())
}

/// The images as one animation, for formats that store one. The loop count is `-loop`,
/// or the first image's.
fn animation(images: &[Picture], loop_count: Option<u32>) -> Res<Picture> {
    let first = &images[0];
    let mut pictures: Vec<Image> = images.iter().map(|p| p.image.clone()).collect();
    let size = first.dimensions();
    if let Some(other) = pictures.iter().find(|p| p.dimensions() != size) {
        return Err(format!(
            "the frames of an animation must have the same size, the first is {}x{} and another {}x{}; use -extent to make them the same",
            size.0, size.1, other.dimensions().0, other.dimensions().1
        ));
    }
    harmonize(&mut pictures)?;
    let (depth, colorspace) = (pictures[0].depth(), pictures[0].colorspace());
    let frames = pictures.iter().flat_map(|p| p.frames_ref().iter().cloned()).collect();
    let mut image = Image::new_frames(frames, depth, size.0, size.1, colorspace);
    // the first image's metadata, after it was brought to the common depth and colorspace
    *image.metadata_mut() = pictures[0].metadata().clone();
    let loops = loop_count.or(first.metadata().loop_count()).unwrap_or(0);
    image.metadata_mut().set_loop_count(Some(loops));
    Ok(Picture { image, info: first.info.clone() })
}

/// The `-density` that draws an MVG file at its own size
const MVG_DENSITY: f64 = 96.0;

/// Read a file, or make a solid color image of `size`
fn read_image(spec: &str, size: Option<(usize, usize)>) -> Res<(Image, Info)> {
    // solid color images, e.g. -size 100x100 xc:red
    for prefix in ["xc:", "canvas:"] {
        if let Some(color) = spec.strip_prefix(prefix) {
            let color = if color.is_empty() { [1.0; 4] } else { parse_color(color)? };
            let (w, h) = size.unwrap_or((1, 1));
            let magick = prefix.trim_end_matches(':').to_ascii_uppercase();
            let info = Info { filename: spec.to_string(), magick, ..Info::default() };
            return Ok((solid(w, h, color)?, info));
        }
    }
    let path = strip_format_prefix(spec);
    let data = read_data(path)?;
    let bytes = Some(data.len() as u64);
    let image = Image::read(Cursor::new(data), DecoderOptions::new_cmd())
        .map_err(|e| format!("unable to read image `{spec}`: {e}"))?;
    let magick = image.metadata().image_format().map_or_else(String::new, magick_name);
    Ok((image, Info { filename: path.to_string(), magick, bytes, file: true, ..Info::default() }))
}

/// What ImageMagick calls a format
fn magick_name(format: ImageFormat) -> String {
    match format {
        ImageFormat::JPEG_XL => "JXL".to_string(),
        ImageFormat::JPEG_2000 => "JP2".to_string(),
        other => format!("{other:?}").to_uppercase(),
    }
}

/// Run `f` on the images of `list`. Images keep where they came from if there are as
/// many afterwards, otherwise all have the first one's.
fn with_images(list: &mut Vec<Picture>, f: impl FnOnce(&mut Vec<Image>) -> Res) -> Res {
    let infos: Vec<Info> = list.iter().map(|p| p.info.clone()).collect();
    let mut images: Vec<Image> = std::mem::take(list).into_iter().map(|p| p.image).collect();
    let result = f(&mut images);
    let same = images.len() == infos.len();
    *list = images
        .into_iter()
        .enumerate()
        .map(|(i, image)| Picture { image, info: infos[if same { i } else { 0 }].clone() })
        .collect();
    result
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
fn write_raw(path: &str, images: &[Picture], colorspace: ColorSpace) -> Res {
    let mut data = vec![];
    for image in images {
        let mut image = image.image.clone();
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

/// `black[,white][,gamma][%][!]` of `-level`: the black and white points as fractions,
/// the gamma, and whether `!` asks for the inverse. Without `%` the points are 16 bit
/// values. A missing white point is as far from white as black is from black.
fn parse_level(arg: &str) -> Res<(f64, f64, f64, bool)> {
    let percent = arg.contains('%');
    let inverse = arg.contains('!');
    let numbers: Vec<f64> = arg
        .replace(['%', '!'], "")
        .split([',', 'x', 'X', '/'])
        .filter(|v| !v.trim().is_empty())
        .map(|v| parse_f64(v, "level"))
        .collect::<Res<_>>()?;
    let scale = if percent { 100.0 } else { 65535.0 };
    let (black, white, gamma) = match numbers[..] {
        [black] => (black / scale, 1.0 - black / scale, 1.0),
        [black, white] => (black / scale, white / scale, 1.0),
        [black, white, gamma] => (black / scale, white / scale, gamma),
        _ => return Err(format!("invalid level `{arg}`, expected black[,white][,gamma]")),
    };
    Ok((black, white, gamma, inverse))
}

/// The `+x+y` of `-roll`, where `y` may be missing, and whether they are percentages. A
/// size before them is ignored.
fn parse_offsets(arg: &str) -> Res<(i64, i64, bool)> {
    let err = || format!("invalid offset `{arg}`, expected +x+y");
    let percent = arg.contains('%');
    let arg = arg.trim().replace('%', "");
    let start = arg.find(['+', '-']).ok_or_else(err)?;
    let mut numbers = vec![];
    let mut rest = &arg[start..];
    while !rest.is_empty() {
        let end = rest[1..].find(['+', '-']).map_or(rest.len(), |i| i + 1);
        let value = rest[..end].parse::<f64>().ok().filter(|v| v.is_finite()).ok_or_else(err)?;
        numbers.push(value as i64);
        rest = &rest[end..];
    }
    match numbers[..] {
        [x] => Ok((x, 0, percent)),
        [x, y] => Ok((x, y, percent)),
        _ => Err(err()),
    }
}

/// `WxH` of `-shave`: `10` is `10x10`, but `x10` doesn't shave the sides
fn parse_shave(arg: &str, (w, h): (usize, usize)) -> Res<(usize, usize)> {
    let (size, _) = split_offset(arg)?;
    let size = parse_size(size)?;
    let width = size.width.unwrap_or(0.0);
    let height = size.height.unwrap_or(width);
    Ok(if size.percent {
        ((w as f64 * width / 100.0).round() as usize, (h as f64 * height / 100.0).round() as usize)
    } else {
        (width.round() as usize, height.round() as usize)
    })
}

/// `WxH+x+y` of `-chop` and `-splice`, with the position moved by `gravity` as
/// ImageMagick does. A missing width or height is the image's, a missing offset 0.
fn gravity_geometry(
    arg: &str, (w, h): (usize, usize), gravity: Gravity,
) -> Res<(usize, usize, i64, i64)> {
    let arg = arg.trim();
    let (size_part, offset) = match arg.find(['+', '-']) {
        Some(start) => (&arg[..start], Some(&arg[start..])),
        None => (arg, None),
    };
    let (x, y) = match offset {
        Some(offset) => {
            let (x, y, _) = parse_offsets(offset)?;
            (x, y)
        }
        None => (0, 0),
    };
    let (gw, gh) = if size_part.is_empty() {
        (w, h)
    } else {
        let size = parse_size(size_part)?;
        if size.percent {
            let pw = size.width.or(size.height).unwrap_or(100.0);
            let ph = size.height.or(size.width).unwrap_or(100.0);
            ((w as f64 * pw / 100.0).round() as usize, (h as f64 * ph / 100.0).round() as usize)
        } else {
            (
                size.width.map_or(w, |v| v.round() as usize),
                size.height.map_or(h, |v| v.round() as usize),
            )
        }
    };
    let x = match gravity {
        Gravity::NorthEast | Gravity::East | Gravity::SouthEast => {
            (w as i64).saturating_sub(gw as i64).saturating_sub(x)
        }
        Gravity::North | Gravity::South | Gravity::Center => {
            (w as f64 / 2.0 - gw as f64 / 2.0 + x as f64) as i64
        }
        _ => x,
    };
    let y = match gravity {
        Gravity::SouthWest | Gravity::South | Gravity::SouthEast => {
            (h as i64).saturating_sub(gh as i64).saturating_sub(y)
        }
        Gravity::West | Gravity::East | Gravity::Center => {
            (h as f64 / 2.0 - gh as f64 / 2.0 + y as f64) as i64
        }
        _ => y,
    };
    Ok((gw, gh, x, y))
}

/// What `-chop` removes, limited as ImageMagick does: `None` if it is not inside the image
/// or would leave nothing
fn chop_area(
    (w, h): (usize, usize), (mut cw, mut ch): (usize, usize), (mut x, mut y): (i64, i64),
) -> Option<(usize, usize, usize, usize)> {
    // a negative position makes the area smaller
    for (size, position) in [(&mut cw, &mut x), (&mut ch, &mut y)] {
        if *position < 0 {
            *size = size.checked_sub(usize::try_from(position.unsigned_abs()).ok()?)?;
            *position = 0;
        }
    }
    let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
    if x > w || y > h {
        return None;
    }
    let (cw, ch) = (cw.min(w - x), ch.min(h - y));
    (cw < w && ch < h).then_some((cw, ch, x, y))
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
    if settings.blend {
        return Err("-compose Blend is only supported by -composite".to_string());
    }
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
        "point" => ResizeMethod::Nearest,
        "box" => ResizeMethod::Box,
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
    if settings.blend {
        return blend(pair, (x, y), settings);
    }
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

/// `-compose Blend`: the source's share of each pixel is the first number of
/// `compose:args`, a percentage, and the destination gets the rest
fn blend(mut pair: Vec<Image>, at: (usize, usize), settings: &Settings) -> Res<Image> {
    let args = settings
        .compose_args
        .as_deref()
        .ok_or("-compose Blend needs -define compose:args=percent")?;
    let numbers = parse_number_list(&args.replace(['x', 'X', '%'], ","))?;
    let source = match numbers[..] {
        [source] => source,
        [source, dest] if (source + dest - 100.0).abs() < 1e-3 => source,
        _ => {
            return Err(format!(
                "compose:args `{args}` is not supported, give one percentage for the source (the destination gets the rest)"
            ))
        }
    };
    let src = pair.pop().unwrap();
    let mut dst = pair.pop().unwrap();
    if at != (0, 0) || src.dimensions() != dst.dimensions() {
        return Err("-compose Blend needs two images of the same size, at +0+0".to_string());
    }
    Blend::new(source / 100.0)
        .blend(&src, &mut dst)
        .map_err(|e| format!("Blend: {e}"))?;
    Ok(dst)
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
        "edge" => exec(&Edge::new(parse_radius_sigma(arg)?.0), image)?,
        "emboss" => {
            let (radius, sigma, _) = parse_radius_sigma(arg)?;
            exec_draw(&Emboss::new(radius, sigma.unwrap_or(1.0)), image)?;
        }
        // one histogram of the brightness, or one for each channel given with -channel
        "equalize" => exec_draw(&Equalize::new().per_channel(!settings.channel.is_all()), image)?,
        "despeckle" => exec(&Despeckle::new(), image)?,
        "level" => {
            let (black, white, gamma, inverse) = parse_level(arg)?;
            let level = if plus || inverse {
                Level::inverse(black, white, gamma)
            } else {
                Level::new(black, white, gamma)
            };
            exec(&level, image)?;
        }
        // all channels together, or each of those given with -channel on its own
        "auto-level" => exec(&AutoLevel::new().per_channel(!settings.channel.is_all()), image)?,
        "bilateral-blur" => {
            let (width, height, rest) = parse_radius_sigma(arg)?;
            let height = height.unwrap_or(width);
            if !(width >= 0.0 && height >= 0.0) {
                return Err(format!("invalid argument `{arg}`, expected width[xheight]"));
            }
            let diagonal = width.hypot(height);
            let intensity = rest.first().copied().unwrap_or(diagonal);
            let spatial = rest.get(1).copied().unwrap_or(0.25 * diagonal);
            let blur =
                BilateralBlur::new(width as usize, height as usize).with_sigmas(intensity, spatial);
            exec_draw(&blur, image)?;
        }
        "roll" => {
            let (x, y, percent) = parse_offsets(arg)?;
            let (w, h) = image.dimensions();
            // as in ImageMagick, a percentage is multiplied by a whole number of pixels
            let (x, y) = if percent {
                (x * (w as f64 / 100.0) as i64, y * (h as f64 / 100.0) as i64)
            } else {
                (x, y)
            };
            exec(&Roll::new(x, y), image)?;
        }
        "brightness-contrast" => {
            let numbers = parse_number_list(&arg.replace(['x', 'X', '%'], ","))?;
            let (brightness, contrast) = match numbers[..] {
                [b] => (f64::from(b), 0.0),
                [b, c] => (f64::from(b), f64::from(c)),
                _ => return Err(format!("invalid argument `{arg}`, expected brightness[xcontrast]")),
            };
            // ImageMagick's line through the middle gray: value * slope + intercept
            let slope = if contrast < 0.0 {
                0.01 * contrast + 1.0
            } else if contrast < 100.0 {
                100.0 / (100.0 - contrast)
            } else {
                // a step at the middle
                1e12
            };
            let intercept = (0.01 * brightness - 0.5) * slope + 0.5;
            exec(&Level::inverse(intercept, intercept + slope, 1.0), image)?;
        }
        "distort" => {
            let transform = distortion(arg, &args[1], image.dimensions())?;
            let background = settings.virtual_pixel.unwrap_or(settings.background);
            prepare_for_fill(image, background)?;
            let distort = AffineDistort::new(transform)
                .with_background_rgba(background)
                .keep_size(!plus);
            exec(&distort, image)?;
        }
        // ---- zune's own, ImageMagick has nothing like them ----
        "zune-bilateral" => {
            let n = numbers(arg, 3, "diameter,sigma-color,sigma-space")?;
            exec(&BilateralFilter::new(n[0] as i32, n[1], n[2]), image)?;
        }
        "zune-box-blur" => {
            let radius = parse_f64(arg, "radius")?;
            if !(radius >= 0.0 && radius.fract() == 0.0) {
                return Err(format!("invalid radius `{arg}`, expected a whole number"));
            }
            exec(&BoxBlur::new(radius as usize), image)?;
        }
        "zune-brighten" => exec(&Brighten::new(parse_f64(arg, "amount")? as f32), image)?,
        "zune-contrast" => exec(&Contrast::new(parse_f64(arg, "amount")? as f32), image)?,
        "zune-exposure" => {
            let n = parse_number_list(arg)?;
            let (exposure, black) = match n[..] {
                [e] => (e, 0.0),
                [e, b] => (e, b),
                _ => return Err(format!("invalid argument `{arg}`, expected exposure[,black]")),
            };
            exec(&Exposure::new(exposure, black), image)?;
        }
        "zune-sobel" => exec(&Sobel::new(), image)?,
        "zune-scharr" => exec(&Scharr::new(), image)?,
        "zune-mirror" => {
            let mode = match arg.to_lowercase().as_str() {
                "north" | "top" => MirrorMode::North,
                "south" | "bottom" => MirrorMode::South,
                "east" | "right" => MirrorMode::East,
                "west" | "left" => MirrorMode::West,
                _ => return Err(format!("invalid half `{arg}`, expected North, South, East or West")),
            };
            exec(&Mirror::new(mode), image)?;
        }
        "zune-color-transform" => {
            let profile = match arg.to_lowercase().as_str() {
                "srgb" => ColorProfiles::sRGB,
                "adobe-rgb" | "adobergb" => ColorProfiles::AdobeRgb,
                "display-p3" => ColorProfiles::DisplayP3,
                "display-p3-pq" => ColorProfiles::DisplayP3PQ,
                "bt2020" => ColorProfiles::Bt2020,
                "dci-p3" => ColorProfiles::DciP3,
                "acescg" => ColorProfiles::ACEScgLinear,
                "lab" => ColorProfiles::LAB,
                _ => {
                    return Err(format!(
                        "unknown profile `{arg}`, expected sRGB, Adobe-RGB, Display-P3, Display-P3-PQ, BT2020, DCI-P3, ACEScg or Lab"
                    ))
                }
            };
            exec(&ColorTransform::new(profile), image)?;
        }
        "shave" => {
            let (w, h) = image.dimensions();
            let (sw, sh) = parse_shave(arg, (w, h))?;
            if sw.saturating_mul(2) >= w || sh.saturating_mul(2) >= h {
                log::warn!("-shave {arg}: the image is too small, it is left as it is");
            } else {
                exec(&Crop::new(w - 2 * sw, h - 2 * sh, sw, sh), image)?;
            }
        }
        "chop" => {
            let (w, h) = image.dimensions();
            let (cw, ch, x, y) = gravity_geometry(arg, (w, h), settings.gravity)?;
            match chop_area((w, h), (cw, ch), (x, y)) {
                Some((cw, ch, x, y)) => exec(&Chop::new(cw, ch, x, y), image)?,
                None => {
                    log::warn!("-chop {arg}: the area is not inside the image, it is left as it is");
                }
            }
        }
        "splice" => {
            let (w, h) = image.dimensions();
            let (sw, sh, x, y) = gravity_geometry(arg, (w, h), settings.gravity)?;
            // ImageMagick moves the new area once more by gravity, by its width for west
            let (dx, dy) = match settings.gravity {
                Gravity::NorthWest => (0, 0),
                Gravity::North => (sw / 2, 0),
                Gravity::NorthEast => (sw, 0),
                Gravity::West => (0, sw / 2),
                Gravity::Center => (sw / 2, sh / 2),
                Gravity::East => (sw, sh / 2),
                Gravity::SouthWest => (0, sh),
                Gravity::South => (sw / 2, sh),
                Gravity::SouthEast => (sw, sh),
            };
            let x = x.saturating_add(dx as i64).clamp(0, w as i64) as usize;
            let y = y.saturating_add(dy as i64).clamp(0, h as i64) as usize;
            let color = settings.background;
            prepare_for_fill(image, color)?;
            let gray = color[0] == color[1] && color[1] == color[2];
            if image.colorspace().is_grayscale() && !gray {
                let alpha = image.colorspace().has_alpha();
                convert(image, if alpha { ColorSpace::RGBA } else { ColorSpace::RGB })?;
            }
            exec(&Splice::new(sw, sh, x, y).with_color(color), image)?;
        }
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
