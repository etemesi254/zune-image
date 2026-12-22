/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! The supported ImageMagick options and the command line tokenizer.

/// What kind of option this is, which decides when it takes effect.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Kind {
    /// Changes a setting used by later operators, persists until changed
    Setting,
    /// Runs on every image in the current list
    Operator,
    /// Runs on the image list as a whole (combines, reorders, removes images)
    Sequence,
}

/// How faithfully an option is supported
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Support {
    Full,
    /// Supported, with a difference from ImageMagick worth knowing about
    Partial(&'static str),
    /// Accepted for compatibility but has no effect
    Ignored,
}

pub struct OptionSpec {
    pub name: &'static str,
    /// Number of arguments for `-name`, `None` if only `+name` exists
    pub minus: Option<usize>,
    /// Number of arguments for `+name`, `None` if only `-name` exists
    pub plus: Option<usize>,
    pub kind: Kind,
    pub usage: &'static str,
    pub summary: &'static str,
    pub support: Support,
}

const fn opt(
    name: &'static str, minus: Option<usize>, plus: Option<usize>, kind: Kind, usage: &'static str,
    summary: &'static str, support: Support,
) -> OptionSpec {
    OptionSpec {
        name,
        minus,
        plus,
        kind,
        usage,
        summary,
        support,
    }
}

use Kind::{Operator, Sequence, Setting};
use Support::{Full, Ignored, Partial};

#[rustfmt::skip]
pub const OPTIONS: &[OptionSpec] = &[
    // settings
    opt("affine", Some(1), Some(0), Setting, "-affine sx,rx,ry,sy[,tx,ty]", "transformation for -draw", Full),
    opt("antialias", Some(0), Some(0), Setting, "-antialias / +antialias", "smooth the edges of -draw and -annotate, or not", Full),
    opt("background", Some(1), Some(0), Setting, "-background color", "background color for -extent", Full),
    opt("bordercolor", Some(1), Some(0), Setting, "-bordercolor color", "border color for -border, and for filltoborder in -draw", Full),
    opt("box", Some(1), Some(0), Setting, "-box color", "same as -undercolor", Full),
    opt("channel", Some(1), Some(0), Setting, "-channel type / +channel", "limit later operators to some channels (R, G, B, A, C, M, Y, K, RGB, 0,2, …)", Partial("as in ImageMagick 7, operators change alpha too unless `-channel` leaves it out; `sync` is accepted and ignored")),
    opt("compose", Some(1), Some(0), Setting, "-compose operator", "composition method for -composite", Partial("Over, Src/Copy, Dst, SrcIn, SrcOut, DstIn, DstOut, Xor, Clear, SrcAtop, DstOver, DstAtop, Plus, Multiply, Screen, Overlay, Darken, Lighten, ColorDodge, ColorBurn, HardLight, SoftLight, Difference and Exclusion only")),
    opt("define", Some(1), Some(1), Setting, "-define key=value", "format and operator hints", Ignored),
    opt("density", Some(1), Some(0), Setting, "-density geometry", "text resolution, -pointsize is in pixels at 72; scales MVG files, 96 is their own size", Partial("one value for both directions, and not saved in the output")),
    opt("direction", Some(1), Some(0), Setting, "-direction type", "text direction", Partial("left-to-right only")),
    opt("encoding", Some(1), Some(0), Setting, "-encoding type", "text encoding", Partial("Unicode only")),
    opt("family", Some(1), Some(0), Setting, "-family name", "font family for text, when there is no -font", Full),
    opt("fill", Some(1), Some(0), Setting, "-fill color|file", "color, or image to repeat, for -draw, -annotate, -opaque and -floodfill", Full),
    opt("filter", Some(1), Some(0), Setting, "-filter type", "resampling filter for -resize", Partial("Lanczos, Lanczos2, Mitchell, Catrom, Cubic, Spline, Hermite, Sinc and Triangle only")),
    opt("font", Some(1), Some(0), Setting, "-font name|file", "font for text: a file or the name of an installed font", Full),
    opt("fuzz", Some(1), Some(0), Setting, "-fuzz distance[%]", "how different colors can be and still match, for -trim, -opaque, -transparent, -floodfill and -draw", Partial("raw values are 16 bit (0-65535) as in a Q16 ImageMagick")),
    opt("geometry", Some(1), Some(0), Setting, "-geometry +x+y", "position of the overlay for -composite", Partial("offset only, a size is not supported")),
    opt("gravity", Some(1), Some(0), Setting, "-gravity type", "what -composite, -crop, -extent and text positions are relative to", Full),
    opt("interlace", Some(1), Some(0), Setting, "-interlace type", "progressive output (Plane, Line, JPEG)", Full),
    opt("interline-spacing", Some(1), Some(0), Setting, "-interline-spacing value", "extra space between lines of text", Full),
    opt("interword-spacing", Some(1), Some(0), Setting, "-interword-spacing value", "extra space between words", Full),
    opt("kerning", Some(1), Some(0), Setting, "-kerning value", "extra space between letters", Full),
    opt("pointsize", Some(1), Some(0), Setting, "-pointsize value", "size of text, 12 without it", Full),
    opt("quality", Some(1), Some(0), Setting, "-quality value", "compression quality of the output", Full),
    opt("quiet", Some(0), Some(0), Setting, "-quiet", "suppress warnings", Full),
    opt("respect-parentheses", Some(0), Some(0), Setting, "-respect-parentheses", "keep settings local to parentheses (settings are always global here)", Ignored),
    opt("size", Some(1), Some(0), Setting, "-size WxH", "size of xc:, canvas: and MVG images", Full),
    opt("strip", Some(0), None, Setting, "-strip", "remove metadata from the output", Full),
    opt("stretch", Some(1), Some(0), Setting, "-stretch type", "width of the -family font (Condensed, Expanded, ...)", Full),
    opt("stroke", Some(1), Some(0), Setting, "-stroke color", "outline color for -draw and -annotate", Full),
    opt("strokewidth", Some(1), Some(0), Setting, "-strokewidth value", "width of the outline", Full),
    opt("style", Some(1), Some(0), Setting, "-style type", "Normal, Italic or Oblique -family font", Full),
    opt("tile", Some(1), Some(0), Setting, "-tile file", "image to repeat in place of -fill", Full),
    opt("undercolor", Some(1), Some(0), Setting, "-undercolor color", "color behind text", Full),
    opt("units", Some(1), Some(0), Setting, "-units type", "resolution units", Ignored),
    opt("verbose", Some(0), Some(0), Setting, "-verbose", "print what is being done", Full),

    opt("weight", Some(1), Some(0), Setting, "-weight type", "weight of the -family font (Bold, 100 to 900, ...)", Full),

    // image operators
    opt("alpha", Some(1), None, Operator, "-alpha type", "add, remove, flatten or extract the alpha channel", Partial("on, set, off, deactivate, remove, opaque, transparent, extract, associate and disassociate only")),
    opt("annotate", Some(2), None, Operator, "-annotate [angle][xangle][+x+y] text", "write text, see -font, -pointsize, -fill and -gravity", Partial("no shaping, so Arabic, Indic scripts, ligatures and emoji don't work; of the % escapes only %w and %h")),
    opt("auto-orient", Some(0), None, Operator, "-auto-orient", "rotate according to the EXIF orientation", Full),
    opt("blur", Some(1), None, Operator, "-blur radiusxsigma", "gaussian blur", Partial("only sigma is used, radius is derived from it")),
    opt("border", Some(1), None, Operator, "-border geometry", "add a border of -bordercolor", Full),
    opt("color-matrix", Some(1), None, Operator, "-color-matrix matrix", "apply a color matrix", Partial("3x3, 4x4, 5x5 and 6x6 matrices on RGB images, the black (K) row and column are ignored")),
    opt("colorspace", Some(1), None, Operator, "-colorspace type", "convert the colorspace", Partial("sRGB, RGB (linear), Gray, CMYK, HSL, HSV and YCbCr only")),
    opt("contrast-stretch", Some(1), None, Operator, "-contrast-stretch black[xwhite][%]", "stretch levels so the given fractions of pixels become black and white", Full),
    opt("convolve", Some(1), None, Operator, "-convolve kernel", "convolve with a 3x3, 5x5 or 7x7 kernel, normalized to sum to one", Full),
    opt("crop", Some(1), None, Operator, "-crop geometry", "cut out a region, or tiles if no offset is given", Partial("@ tile counts are not supported")),
    opt("depth", Some(1), Some(0), Operator, "-depth value", "change the bit depth (8 or 16)", Full),
    opt("extent", Some(1), None, Operator, "-extent geometry", "set the canvas size, filling with -background", Full),
    opt("draw", Some(1), None, Operator, "-draw string|@file", "draw shapes, paths and text", Partial("the `image` primitive is not supported, use -composite; antialiased edges differ slightly, text is as in -annotate")),
    opt("evaluate", Some(2), None, Operator, "-evaluate operator value", "apply arithmetic to every pixel", Partial("Add, Subtract, Multiply, Divide, Pow, Max, Min and Set only")),
    opt("flip", Some(0), None, Operator, "-flip", "mirror vertically (upside down)", Full),
    opt("floodfill", Some(2), Some(2), Operator, "-floodfill +x+y color / +floodfill +x+y color", "fill the area of that color around a position / the area up to a border of that color", Full),
    opt("flop", Some(0), None, Operator, "-flop", "mirror horizontally", Full),
    opt("fx", Some(1), None, Operator, "-fx expression", "per pixel expression", Partial("zune's expression language: `u` is accepted for the current value, but p[], u.r etc. are not")),
    opt("gamma", Some(1), None, Operator, "-gamma value", "gamma correction, values above 1 lighten", Partial("a single value only")),
    opt("gaussian-blur", Some(1), None, Operator, "-gaussian-blur radiusxsigma", "gaussian blur", Partial("only sigma is used, radius is derived from it")),
    opt("grayscale", Some(1), None, Operator, "-grayscale method", "convert to grayscale", Partial("the method is ignored, Rec. 709 luminance is used")),
    opt("median", Some(1), None, Operator, "-median geometry", "median filter over a WxH neighbourhood", Partial("square neighbourhoods only")),
    opt("modulate", Some(1), None, Operator, "-modulate brightness[,saturation,hue]", "adjust brightness, saturation and hue in percent", Partial("hue rotates in HSV, ImageMagick uses HSL, so hue changes differ slightly")),
    opt("negate", Some(0), None, Operator, "-negate", "invert colors", Full),
    opt("normalize", Some(0), None, Operator, "-normalize", "stretch levels so 2% of pixels are black and 1% white", Full),
    opt("opaque", Some(1), Some(1), Operator, "-opaque color / +opaque color", "change a color to -fill / change all the others", Full),
    opt("profile", Some(1), Some(1), Operator, "-profile file / +profile name", "convert to (or assign) an ICC profile / remove profiles", Partial("ICC profiles only; +profile removes icc, exif or * (both)")),
    opt("repage", Some(1), Some(0), Operator, "+repage", "reset the virtual canvas", Ignored),
    opt("resize", Some(1), None, Operator, "-resize geometry", "resize the image", Full),
    opt("rotate", Some(1), None, Operator, "-rotate degrees[<>]", "rotate clockwise, filling corners with -background", Partial("for angles that are not a multiple of 90, the canvas can be a pixel or two smaller")),
    opt("sample", Some(1), None, Operator, "-sample geometry", "resize by picking the nearest pixels", Full),
    opt("scale", Some(1), None, Operator, "-scale geometry", "resize by averaging (shrink) or repeating (enlarge) pixels", Partial("averages in linear light, ImageMagick averages the stored values")),
    opt("sepia-tone", Some(1), None, Operator, "-sepia-tone threshold", "sepia toning", Partial("colors can differ from ImageMagick's by a few percent")),
    opt("sharpen", Some(1), None, Operator, "-sharpen radiusxsigma", "sharpen the image", Partial("only sigma is used, radius is derived from it")),
    opt("statistic", Some(2), None, Operator, "-statistic type geometry", "replace each pixel with a neighbourhood statistic", Partial("Median, Mean, Maximum, Minimum and Gradient only")),
    opt("threshold", Some(1), None, Operator, "-threshold value[%]", "black and white threshold", Partial("raw values are 16 bit (0-65535) as in a Q16 ImageMagick")),
    opt("thumbnail", Some(1), None, Operator, "-thumbnail geometry", "resize and strip metadata", Full),
    opt("transparent", Some(1), Some(1), Operator, "-transparent color / +transparent color", "make a color transparent / make all the others", Full),
    opt("transpose", Some(0), None, Operator, "-transpose", "mirror along the top-left to bottom-right diagonal", Full),
    opt("transverse", Some(0), None, Operator, "-transverse", "mirror along the bottom-left to top-right diagonal", Full),
    opt("trim", Some(0), None, Operator, "-trim", "remove edges that match the corner color (see -fuzz)", Full),
    opt("type", Some(1), None, Operator, "-type type", "set the image type", Partial("Grayscale, GrayscaleAlpha, TrueColor and TrueColorAlpha only")),
    opt("unsharp", Some(1), None, Operator, "-unsharp radiusxsigma[+gain][+threshold]", "unsharp mask", Partial("only sigma is used, radius is derived from it; gain is limited to 2.55")),

    // sequence operators
    opt("append", Some(0), Some(0), Sequence, "-append / +append", "join images top to bottom / left to right", Full),
    opt("average", Some(0), None, Sequence, "-average", "average all images (same as -evaluate-sequence mean)", Full),
    opt("clone", Some(1), Some(0), Sequence, "-clone indexes / +clone", "copy images from before the parenthesis", Full),
    opt("composite", Some(0), None, Sequence, "-composite", "overlay the second image on the first", Partial("a third (mask) image is not supported")),
    opt("delete", Some(1), Some(0), Sequence, "-delete indexes / +delete", "remove images", Full),
    opt("duplicate", Some(1), Some(0), Sequence, "-duplicate count[,indexes] / +duplicate", "duplicate images", Full),
    opt("evaluate-sequence", Some(1), None, Sequence, "-evaluate-sequence operator", "combine all images", Partial("Mean only")),
    opt("flatten", Some(0), None, Sequence, "-flatten", "composite all images over a -background canvas", Full),
    opt("hald-clut", Some(0), None, Sequence, "-hald-clut", "apply the second image as a Hald color lookup table to the first", Full),
    opt("reverse", Some(0), None, Sequence, "-reverse", "reverse the order of the images", Full),
    opt("smush", Some(1), Some(1), Sequence, "-smush offset / +smush offset", "join images top to bottom / left to right with a gap", Full),
    opt("swap", Some(1), Some(0), Sequence, "-swap index,index / +swap", "swap two images", Full),
    opt("write", Some(1), None, Sequence, "-write filename", "write the current images and continue", Full),
];

pub fn find(name: &str) -> Option<&'static OptionSpec> {
    OPTIONS.iter().find(|o| o.name == name)
}

/// A parsed command line element
#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    /// An input file, or the output when it is the last argument
    File(String),
    /// `(`
    Open,
    /// `)`
    Close,
    Option {
        name: &'static str,
        plus: bool,
        args: Vec<String>,
    },
}

fn is_option(arg: &str) -> bool {
    // a lone "-" is stdin/stdout, and "-5" style numbers are not options
    (arg.starts_with('-') || arg.starts_with('+'))
        && arg.len() > 1
        && arg[1..].starts_with(|c: char| c.is_ascii_alphabetic())
}

/// Split the command line into tokens.
pub fn tokenize(args: &[String]) -> Result<Vec<Token>, String> {
    let mut tokens = vec![];
    let mut iter = args.iter();

    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "(" | "\\(" => tokens.push(Token::Open),
            ")" | "\\)" => tokens.push(Token::Close),
            a if is_option(a) => {
                let plus = a.starts_with('+');
                let name = a[1..].to_lowercase();
                let spec = find(&name).ok_or_else(|| {
                    format!("unrecognized or unsupported option `{a}`, see `zune magick -help` for the supported options")
                })?;
                let count = if plus { spec.plus } else { spec.minus }.ok_or_else(|| {
                    let other = if plus { '-' } else { '+' };
                    format!(
                        "`{a}` is not an option, did you mean `{other}{}`?",
                        spec.name
                    )
                })?;
                let args = (0..count)
                    .map(|_| {
                        iter.next()
                            .cloned()
                            .ok_or_else(|| format!("option `{a}` requires an argument"))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                tokens.push(Token::Option {
                    name: spec.name,
                    plus,
                    args,
                });
            }
            file => tokens.push(Token::File(file.to_string())),
        }
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(args: &[&str]) -> Vec<String> {
        args.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn tokenizes() {
        let t = tokenize(&s(&[
            "in.png", "-resize", "50%", "(", "b.png", "+repage", ")", "+append", "out.png",
        ]))
        .unwrap();
        assert_eq!(t.len(), 8);
        assert_eq!(t[0], Token::File("in.png".into()));
        assert!(
            matches!(&t[1], Token::Option { name: "resize", plus: false, args } if args == &["50%"])
        );
        assert_eq!(t[2], Token::Open);
        assert!(
            matches!(&t[4], Token::Option { name: "repage", plus: true, args } if args.is_empty())
        );
        assert_eq!(t[7], Token::File("out.png".into()));
    }

    #[test]
    fn errors() {
        assert!(tokenize(&s(&["a.png", "-distort", "x", "b.png"])).is_err());
        assert!(tokenize(&s(&["a.png", "-resize"])).is_err());
        assert!(tokenize(&s(&["a.png", "+strip"])).is_err());
    }

    #[test]
    fn negative_numbers_and_stdin_are_not_options() {
        let t = tokenize(&s(&["-", "-smush", "-10", "-"])).unwrap();
        assert_eq!(t[0], Token::File("-".into()));
        assert!(matches!(&t[1], Token::Option { args, .. } if args == &["-10"]));
    }

    #[test]
    fn names_are_unique_and_lowercase() {
        for (i, a) in OPTIONS.iter().enumerate() {
            assert_eq!(a.name, a.name.to_lowercase());
            assert!(
                OPTIONS[i + 1..].iter().all(|b| b.name != a.name),
                "{}",
                a.name
            );
        }
    }
}
