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
    if let Some(
        tool @ ("identify" | "composite" | "montage" | "compare" | "stream" | "display" | "animate"
        | "import" | "conjure"),
    ) = args.first().map(String::as_str)
    {
        return Err(format!(
            "`magick {tool}` is not supported, only the convert style `zune magick input [options] output`"
        ));
    }
    let tokens = tokenize(args)?;
    Interpreter::new().run(tokens)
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
        for o in OPTIONS.iter().filter(|o| o.kind == kind) {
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
                Support::Full => {}
            }
        }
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
  name-1.ext, ...

  rgb:, rgba:, bgr:, bgra:, gray: and graya: (or the same extension) write the pixels
  with no header, 8 or 16 bit (native byte order) as set by -depth. They cannot be
  read."
    );
    out
}

#[cfg(test)]
mod tests;
