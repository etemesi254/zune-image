/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! `zune magick`: an ImageMagick compatible command line.
//!
//! This accepts ImageMagick's `magick`/`convert` syntax, e.g.
//!
//! ```text
//! zune magick in.jpg -resize 50% -sharpen 0x1 out.png
//! zune magick bg.png \( logo.png -resize 20% \) -gravity southeast -geometry +10+10 -composite out.png
//! ```
//!
//! Commands are run from left to right like ImageMagick does, mapping each option
//! onto the matching zune image processor. Options zune does not support are
//! rejected with an error instead of being silently ignored.

mod color;

pub(crate) use color::parse_color;
mod format;
mod geometry;
mod interpreter;
mod options;

use std::fmt::Write;

use log::LevelFilter;

use crate::magick::interpreter::Interpreter;
use crate::magick::options::{tokenize, Kind, Support, Token, OPTIONS};

/// Run an ImageMagick style command, `args` excludes `zune magick` itself.
pub fn run(args: &[String]) -> Result<(), String> {
    let mut args = args;
    // `magick convert ...` is ImageMagick 6 syntax that ImageMagick 7 still accepts
    if args.first().map(String::as_str) == Some("convert") {
        args = &args[1..];
    }
    if args.first().map(String::as_str) == Some("mogrify") {
        return mogrify(&args[1..]);
    }
    if args.first().map(String::as_str) == Some("identify") {
        return identify(&args[1..]);
    }
    if let Some(
        tool @ ("composite" | "montage" | "stream" | "display" | "animate" | "import"
        | "conjure"),
    ) = args.first().map(String::as_str)
    {
        return Err(format!(
            "`magick {tool}` is not supported, only the convert style `zune magick input [options] output`"
        ));
    }
    let tokens = tokenize(args)?;
    Interpreter::new().run(tokens)
}

/// `magick compare -metric SSIM a b [null:]`: how different two images are, written to
/// standard error as ImageMagick does. `Ok(true)` if they are the same.
fn compare(args: &[String]) -> Result<bool, String> {
    let mut metric = None;
    let mut files = vec![];
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-metric" => metric = Some(iter.next().ok_or("option `-metric` requires an argument")?),
            // these only change what ImageMagick prints or how fast it is
            "-quiet" | "-verbose" => {}
            a if a.starts_with('-') && a.len() > 1 => {
                return Err(format!("`compare` takes -metric, not {a}"))
            }
            file => files.push(file.to_string()),
        }
    }
    let metric = metric.ok_or("`compare` needs -metric SSIM or -metric DSSIM")?;
    if !(metric.eq_ignore_ascii_case("ssim") || metric.eq_ignore_ascii_case("dssim")) {
        return Err(format!("metric `{metric}` is not supported, only SSIM and DSSIM"));
    }
    match files.len() {
        2 => {}
        3 if files[2] == "null:" => {}
        3 => {
            return Err(
                "`compare` can't write a difference image, give null: as the output".to_string()
            )
        }
        _ => return Err("`compare` needs two images, and optionally null:".to_string()),
    }
    let images: Vec<_> = files[..2]
        .iter()
        .map(|file| Interpreter::new().read_first(file))
        .collect::<Result<_, _>>()?;
    let similarity = Interpreter::similarity(&images[0], &images[1])?;
    // ImageMagick 7 prints the dissimilarity for both metrics, (1 - SSIM) / 2, scaled
    // to 65535 and as is
    let distortion = ((1.0 - similarity) / 2.0).max(0.0);
    eprint!(
        "{} ({})",
        format::format_g(distortion * 65535.0, 6),
        format::format_g(distortion, 6)
    );
    Ok(distortion < 1e-6)
}

/// `magick identify [-format string] [-precision n] files...`: a line about each image of
/// each file
fn identify(args: &[String]) -> Result<(), String> {
    // -ping only makes ImageMagick faster
    let args: Vec<String> = args
        .iter()
        .filter(|a| a.as_str() != "-ping")
        .cloned()
        .collect();
    let tokens = tokenize(&args)?;
    let mut settings = vec![];
    let mut files = vec![];
    for token in tokens {
        match token {
            Token::File(file) => files.push(file),
            Token::Option {
                name: "verbose",
                plus: false,
                ..
            } => return Err("`identify -verbose` is not supported, use -format".to_string()),
            Token::Option {
                name: "format" | "precision" | "quiet" | "density" | "units",
                ..
            } => {
                settings.push(token);
            }
            Token::Option { name, .. } => {
                return Err(format!(
                    "`identify` takes -format and -precision, not -{name}"
                ))
            }
            _ => return Err("parentheses are not supported in `identify`".to_string()),
        }
    }
    if files.is_empty() {
        return Err("no files to identify".to_string());
    }
    for file in files {
        let mut tokens = settings.clone();
        tokens.extend([Token::File(file), Token::File("info:".to_string())]);
        let mut interpreter = Interpreter::new();
        interpreter.identify = true;
        interpreter.run(tokens)?;
    }
    Ok(())
}

/// `magick mogrify [options] files...`
fn mogrify(args: &[String]) -> Result<(), String> {
    // -format and -path only exist in mogrify, so they are taken out before tokenizing
    let mut format = None;
    let mut path = None;
    let mut rest = vec![];
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-format" => {
                format = Some(
                    iter.next()
                        .ok_or("option `-format` requires an argument")?
                        .clone(),
                )
            }
            "-path" => {
                path = Some(
                    iter.next()
                        .ok_or("option `-path` requires an argument")?
                        .clone(),
                )
            }
            _ => rest.push(arg.clone()),
        }
    }
    let mut options = vec![];
    let mut files = vec![];
    for token in tokenize(&rest)? {
        match token {
            Token::File(f) => files.push(f),
            Token::Open | Token::Close => {
                return Err("parentheses are not supported by mogrify".to_string())
            }
            option => options.push(option),
        }
    }
    Interpreter::run_mogrify(&options, &files, format.as_deref(), path.as_deref())
}

/// Entry point for `zune magick`, returns the process exit code.
pub fn main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-help" | "--help" | "-h" | "help") {
        print!("{}", help());
        return 0;
    }
    if matches!(args[0].as_str(), "-version" | "--version") {
        println!(
            "zune magick {}, an ImageMagick compatible command line for zune-image",
            env!("CARGO_PKG_VERSION")
        );
        return 0;
    }

    let level = if args.iter().any(|a| a == "-verbose") {
        LevelFilter::Info
    } else if args.iter().any(|a| a == "-quiet") {
        LevelFilter::Error
    } else {
        LevelFilter::Warn
    };
    let _ = simple_logger::SimpleLogger::new().with_level(level).init();

    if args[0] == "compare" {
        // as in ImageMagick: 0 when the images are the same, 1 when they differ, 2 on
        // errors
        return match compare(&args[1..]) {
            Ok(same) => i32::from(!same),
            Err(e) => {
                eprintln!("zune magick: {e}");
                2
            }
        };
    }
    match run(args) {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("zune magick: {e}");
            1
        }
    }
}

/// Help text, generated from the option table
pub fn help() -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "zune magick {}: an ImageMagick compatible command line

USAGE:
  zune magick input-file [options] [more input files and options] output-file

Commands run from left to right as in ImageMagick: files are read where they appear,
operators apply to every image read so far, and \\( \\) start a separate list of images.
Settings like -gravity apply to the operators after them.

EXAMPLES:
  zune magick photo.jpg -auto-orient -resize 1200x1200 -quality 85 out.jpg
  zune magick a.png b.png +append side-by-side.png
  zune magick bg.png \\( logo.png -resize 20% \\) -gravity southeast -geometry +10+10 -composite out.png
  zune magick in.png -crop 256x256 tile.png          (writes tile-0.png, tile-1.png, ...)
  zune magick -size 800x600 xc:white logo.png -gravity center -composite card.png

COMPARE (how different two images are):
  zune magick compare -metric SSIM a.png b.png null:
    writes (1 - SSIM) / 2 to standard error, as 0-65535 and 0-1, and exits with 1 if
    the images differ. SSIM and DSSIM only, which ImageMagick 7 prints the same way;
    values differ from ImageMagick's by about 1%.

MOGRIFY (edit files in place):
  zune magick mogrify [options] files...
  zune magick mogrify -resize 50% *.jpg                  (replaces each file)
  zune magick mogrify -format png -path out/ -trim *.jpg (writes out/NAME.png)

Options not listed here are not supported and give an error.
Options marked * differ from ImageMagick, see the note under them.",
        env!("CARGO_PKG_VERSION")
    );

    for (kind, title) in [
        (
            Kind::Setting,
            "SETTINGS (apply to the operators after them)",
        ),
        (
            Kind::Operator,
            "IMAGE OPERATORS (apply to every image in the current list)",
        ),
        (
            Kind::Sequence,
            "SEQUENCE OPERATORS (work on the list of images)",
        ),
    ] {
        let _ = writeln!(out, "\n{title}:");
        for o in OPTIONS
            .iter()
            .filter(|o| o.kind == kind && o.support != Support::Zune)
        {
            let marker = match o.support {
                Support::Full => ' ',
                _ => '*',
            };
            let _ = writeln!(out, " {marker}{:<42} {}", o.usage, o.summary);
            match o.support {
                Support::Partial(note) => {
                    let _ = writeln!(out, "   {:<42} note: {note}", "");
                }
                Support::Ignored => {
                    let _ = writeln!(out, "   {:<42} note: accepted, but has no effect", "");
                }
                Support::Full | Support::Zune => {}
            }
        }
    }
    let _ = writeln!(
        out,
        "\nZUNE OPERATORS (zune's own, ImageMagick has nothing like them):"
    );
    for o in OPTIONS.iter().filter(|o| o.support == Support::Zune) {
        let _ = writeln!(out, "  {:<42} {}", o.usage, o.summary);
    }
    let _ = writeln!(
        out,
        "\nFILES:
  Input formats are detected from the contents. xc:color and canvas:color create a
  solid image of -size (default 1x1). name.mvg and mvg:name are drawings in the language
  of -draw, on an image of -size or of the first line starting with viewbox in the file,
  filled with -background. They start with the settings before them, such as -fill, and
  can't load images. Drawings can't be written. The output format comes from the
  extension, or a prefix such as png:out.dat. Use - for standard input, and a prefix
  for standard output (png:-). Several output images are written as name-0.ext,
  name-1.ext, ..., or as name%d.ext and name%03d.ext give. A GIF holds all the images,
  as the frames of an animation (see -delay and -loop); they must have the same size.
  The frames of an animated file are read as images of their own.

  info: writes -format for each image, or a line about it, to standard output, and
  info:file to a file. null: writes nothing. zune magick identify [-format string]
  files... writes the lines of info: for each file.

  ESCAPES in -format, -print and info: (numbers have -precision digits):
  %w %h %W %H %g %G %P %O %X %Y   size and page    %m %f %d %e %t %M  format and name
  %b %B   file size                %n %p %s %S      images and index
  %z %q   depth                    %T %D %A         delay, dispose and alpha
  %k      unique colors            %x %y            resolution, always 72
  %r      class and colorspace     %c %l            comment and label, always empty
  %[width] %[height] %[depth] %[channels] %[colorspace] %[type] %[colors] %[opaque]
  %[mean] %[standard-deviation] %[median] %[min] %[max]   over all channels, 0 to 65535
  %[fx:expression]  ImageMagick's language for one value: w, h, n, t, z, mean.r,
                    minima, maxima, standard_deviation, median, p{{x,y}}.g, u, v, s, ^,
                    ?:, functions such as int(), max(), hypot()
  %[pixel:p{{x,y}}] %[hex:p{{x,y}}]   a color, as srgb(255,0,0) or FF0000
  Palette images are told apart only for GIF and gray images, as zune has no palette
  class.

  rgb:, rgba:, bgr:, bgra:, gray: and graya: (or the same extension) write the pixels
  with no header, 8 or 16 bit (native byte order) as set by -depth. They cannot be
  read."
    );
    out
}

#[cfg(test)]
mod tests;
