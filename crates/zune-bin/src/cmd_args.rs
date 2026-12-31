/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use std::ffi::OsString;

use clap::builder::{PossibleValue, PossibleValuesParser};
use clap::{value_parser, Arg, ArgAction, ArgGroup, Command, ValueEnum};
use zune_image::codecs::ImageFormat;

use crate::cmd_args::help_strings::{
    AFFINE_TRANSFORM_HELP, AFTER_HELP, APPEND_HELP, AUTO_LEVEL_HELP, AUTO_ORIENT_HELP, AVERAGE_HELP,
    BILATERAL_BLUR_HELP, BILATERAL_FILTER_HELP, CHOP_HELP, DESPECKLE_HELP, DRAW_HELP, EDGE_HELP,
    EMBOSS_HELP, EQUALIZE_HELP, ICC_TRANSFORM_HELP, INVERSE_LEVEL_HELP, LEVEL_HELP, ROLL_HELP,
    SPLICE_HELP, TRIM_HELP, BLEND_HELP, BOX_BLUR_HELP, BRIGHTEN_HELP, COLORSPACE_HELP,
    COLOR_MATRIX_HELP, COLOR_TRANSFORM_HELP, COMPOSITE_HELP, CONTRAST_HELP, CONVOLVE_HELP,
    CROP_HELP, DELINEARIZE_HELP, DEPTH_HELP, EFFORT_HELP, ENCODE_THREADS_HELP, EXPOSURE_HELP,
    FLIP_HELP, FLOP_HELP, FX_HELP, GAMMA_HELP, GAUSSIAN_BLUR_HELP, GRAYSCALE_HELP,
    HALD_CLUT, HSV_ADJUST_HELP, HUEROTATE_HELP, INVERT_HELP, LIGHTNESS_HELP, LINEARIZE_HELP,
    MEAN_BLUR_HELP, MEDIAN_BLUR_HELP, MIRROR_HELP, PAD_HELP, PREMULTIPLY_HELP, PROGRESSIVE_HELP,
    QUALITY_HELP, RESIZE_HELP, ROTATE_HELP, SATURATE_HELP, SCHARR_HELP,
    SMUSH_HELP, SOBEL_HELP, SSIM_HELP, STATISTIC_HELP, STRETCH_CONTRAST_HELP, STRIP_HELP,
    THRESHOLD_HELP, TRANSPOSE_HELP, UNPREMULTIPLY_HELP, UNSHARPEN_HELP, V_FLIP_HELP,
};

pub mod arg_parsers;
pub mod help_strings;

#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum MmapOptions {
    No,
    Always,
    Auto,
}

impl ValueEnum for MmapOptions {
    fn value_variants<'a>() -> &'a [Self] {
        &[Self::No, Self::Auto, Self::Always]
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        Some(match self {
            Self::No => PossibleValue::new("no"),
            Self::Always => PossibleValue::new("always"),
            Self::Auto => PossibleValue::new("auto"),
        })
    }
}

#[derive(Copy, Clone, Debug)]
pub enum CmdImageFormats {
    Format(ImageFormat),
}
impl ValueEnum for CmdImageFormats {
    fn value_variants<'a>() -> &'a [Self] {
        // formats that can be written
        &[
            Self::Format(ImageFormat::JPEG),
            Self::Format(ImageFormat::JPEG_XL),
            Self::Format(ImageFormat::HDR),
            Self::Format(ImageFormat::Farbfeld),
            Self::Format(ImageFormat::PNG),
            Self::Format(ImageFormat::PPM),
            Self::Format(ImageFormat::QOI),
            Self::Format(ImageFormat::WEBP),
            Self::Format(ImageFormat::GIF),
            Self::Format(ImageFormat::TIFF),
            Self::Format(ImageFormat::TGA),
            Self::Format(ImageFormat::BMP),
        ]
    }

    fn to_possible_value(&self) -> Option<PossibleValue> {
        match self {
            CmdImageFormats::Format(c) => match c {
                ImageFormat::JPEG => Some(PossibleValue::new("jpeg")),
                ImageFormat::PNG => Some(PossibleValue::new("png")),
                ImageFormat::PPM => Some(PossibleValue::new("ppm")),
                ImageFormat::Farbfeld => Some(PossibleValue::new("farbfeld")),
                ImageFormat::QOI => Some(PossibleValue::new("qoi")),
                ImageFormat::JPEG_XL => Some(PossibleValue::new("jxl")),
                ImageFormat::HDR => Some(PossibleValue::new("hdr")),
                ImageFormat::WEBP => Some(PossibleValue::new("webp")),
                ImageFormat::GIF => Some(PossibleValue::new("gif")),
                ImageFormat::TIFF => Some(PossibleValue::new("tiff").alias("tif")),
                ImageFormat::TGA => Some(PossibleValue::new("tga")),
                ImageFormat::BMP => Some(PossibleValue::new("bmp")),
                _ => None,
            },
        }
    }
}
#[rustfmt::skip]
pub fn create_cmd_args() -> Command {
    let (options_args, option_group) = add_operations();
    let (filter_args, filter_group) = add_filters();
    let (encode_args, encode_group) = add_encode_options();
    let (image_args, image_args_group) = add_image_specific_settings();

    Command::new("zune")
        .after_help(AFTER_HELP)
        .author("Caleb Etemesi")
        .version(env!("CARGO_PKG_VERSION"))
        .next_line_help(false)
        .term_width(200)
        .arg(Arg::new("in")
            .short('i')
            .help("Input file to read data from")
            .long("input")
            .action(ArgAction::Append)
            .value_parser(value_parser!(OsString))
            .required(true))
        .arg(Arg::new("out")
            .short('o')
            .long("out")
            .help("Output to write the data to")
            .action(ArgAction::Append)
            .value_parser(value_parser!(OsString))
        )
        .arg(Arg::new("output-format")
            .long("output-format")
            .help("Output format to use when output is command line, to be used in conjunction with '-o -'")
            .value_parser(value_parser!(CmdImageFormats)))
        .arg(Arg::new("mmap")
            .long("mmap")
            .help_heading("ADVANCED")
            //.takes_value(true)
            .help("Influence the use of memory maps")
            .long_help("Change use of memory maps and how they are used for decoding.\nMemory maps are preferred for large images to keep memory usage low.")
            .value_parser(value_parser!(MmapOptions)))
        .arg(Arg::new("all-yes")
            .long("yes")
            .short('y')
            .help("Answer yes to all queries asked")
            .action(ArgAction::SetTrue))
        .arg(Arg::new("view")
            .long("view")
            .help("View image effects after carrying out effects")
            .action(ArgAction::SetTrue))
        .arg(Arg::new("probe")
            .long("probe")
            .help("Probe file for details")
            .long_help("Probe files to extract information, this has the highest priority and overrides all the other options")
            .action(ArgAction::SetTrue))
        .arg(Arg::new("experimental")
            .long("experimental")
            .help("Support experimental image decoders in the command line")
            .action(ArgAction::SetTrue))
        .args(add_logging_options())
        .args(add_settings())
        .args(options_args)
        .group(option_group)
        .args(filter_args)
        .group(filter_group)
        .args(encode_args)
        .group(encode_group)
        .args(image_args)
        .group(image_args_group)
}

fn add_logging_options() -> [Arg; 5] {
    [
        Arg::new("debug")
            .long("debug")
            .action(ArgAction::SetTrue)
            .help_heading("Logging")
            .help("Display debug information and higher"),
        Arg::new("trace")
            .long("trace")
            .action(ArgAction::SetTrue)
            .help_heading("Logging")
            .help("Display very verbose information"),
        Arg::new("warn")
            .long("warn")
            .action(ArgAction::SetTrue)
            .help_heading("Logging")
            .help("Display warnings and errors"),
        Arg::new("info")
            .long("info")
            .action(ArgAction::SetTrue)
            .help_heading("Logging")
            .help("Display information about the decoding options"),
        Arg::new("no-log")
            .long("no-log")
            .action(ArgAction::SetTrue)
            .help_heading("Logging")
            .help("No Logging, do not log anything"),
    ]
}

fn add_settings() -> Vec<Arg> {
    const HELP_HEADING: &str = "Image Settings";
    let mut args = [
        Arg::new("colorspace")
            .long("colorspace")
            .help_heading(HELP_HEADING)
            .help("Change the image colorspace")
            .long_help(COLORSPACE_HELP)
            .hide_possible_values(true)
            .action(ArgAction::Append),
        Arg::new("max-width")
            .long("max-width")
            .help_heading(HELP_HEADING)
            .help("Maximum width of images allowed")
            .default_value("37268")
            .value_parser(value_parser!(usize)),
        Arg::new("max-height")
            .long("max-height")
            .help_heading(HELP_HEADING)
            .help("Maximum height of images allowed")
            .default_value("37268")
            .value_parser(value_parser!(usize)),
        Arg::new("strict")
            .long("strict")
            .help_heading(HELP_HEADING)
            .help("Treat most warnings as errors")
            .action(ArgAction::SetTrue)
            .default_value("false"),
        Arg::new("safe")
            .long("safe")
            .help_heading(HELP_HEADING)
            .help("Do not use unsafe paths routines where possible")
            .long_help("Do not use unsafe paths routines where possible\nMainly used for debugging and testing purposes")
            .action(ArgAction::SetTrue)
            .default_value("false")
    ];
    // list them in order
    args.sort_unstable_by(|x, y| x.get_id().cmp(y.get_id()));
    args.to_vec()
}

/// Make an argument usable in an operation group.
///
/// Every operation is appended so it can be given more than once, and so that
/// `indices_of` returns the position of each occurrence. On/off switches
/// (`SetTrue`) can't be appended, so they become arguments that take no value
/// and record a placeholder each time they are given.
fn as_repeatable(arg: Arg) -> Arg {
    if matches!(arg.get_action(), ArgAction::SetTrue) {
        arg.num_args(0)
            .default_missing_value("true")
            .action(ArgAction::Append)
    } else {
        arg.action(ArgAction::Append)
    }
}

fn add_operations() -> (Vec<Arg>, ArgGroup) {
    static HELP_HEADING: &str = "Image Operations";
    static GROUP: &str = "Operations";

    let mut args = [
        Arg::new("grayscale")
            .long("grayscale")
            .action(ArgAction::SetTrue)
            .help("Convert the image to grayscale")
            .long_help(GRAYSCALE_HELP),
        Arg::new("transpose")
            .long("transpose")
            .action(ArgAction::SetTrue)
            .help("Transpose an image")
            .long_help(TRANSPOSE_HELP),
        Arg::new("flip")
            .long("flip")
            .action(ArgAction::SetTrue)
            .help("Flip an image on the vertical axis")
            .long_help(FLIP_HELP),
        Arg::new("flop")
            .long("flop")
            .action(ArgAction::SetTrue)
            .help("Flop an image")
            .long_help(FLOP_HELP),
        Arg::new("v-flip")
            .long("v-flip")
            .action(ArgAction::SetTrue)
            .help("Flip an image on the vertical axis")
            .long_help(V_FLIP_HELP),
        Arg::new("mirror")
            .long("mirror")
            .value_parser(["north", "south", "east", "west"])
            .help("Mirror the image")
            .long_help(MIRROR_HELP),
        Arg::new("invert")
            .long("invert")
            .action(ArgAction::SetTrue)
            .help("Invert image pixels")
            .long_help(INVERT_HELP),
        Arg::new("brighten")
            .long("brighten")
            .help("Brighten (or darken) an image.")
            .long_help(BRIGHTEN_HELP)
            .allow_negative_numbers(true)
            .value_parser(value_parser!(f32)),
        Arg::new("crop")
            .long("crop")
            .value_names(["width", "height", "x", "y"])
            .value_parser(value_parser!(usize))
            .help("Crop an image")
            .long_help(CROP_HELP),
        Arg::new("threshold")
            .long("threshold")
            .value_names(["threshold", "mode"])
            .help("Replace pixels in an image depending on intensity of the pixel.")
            .long_help(THRESHOLD_HELP),
        Arg::new("gamma")
            .long("gamma")
            .help("Gamma adjust an image")
            .long_help(GAMMA_HELP)
            .value_parser(value_parser!(f32)),
        Arg::new("stretch-contrast")
            .long("stretch-contrast")
            .value_parser(value_parser!(f32))
            .value_names(["lower", "upper"])
            .help("Linearly stretch contrast in an image")
            .long_help(STRETCH_CONTRAST_HELP),
        Arg::new("contrast")
            .long("contrast")
            .value_name("contrast")
            .help("Adjust contrast of the image")
            .long_help(CONTRAST_HELP)
            .allow_negative_numbers(true)
            .value_parser(value_parser!(f32)),
        Arg::new("resize")
            .long("resize")
            .value_name("GEOMETRY[:METHOD]")
            .long_help(RESIZE_HELP)
            .help("Resize an image (e.g., 800x600, 50%, or 800x600:lanczos)"),
        Arg::new("depth")
            .long("depth")
            .help("Change image depth")
            .long_help(DEPTH_HELP)
            .value_parser(value_parser!(u8)),
        Arg::new("auto-orient")
            .long("auto-orient")
            .help("Automatically orient the image based on exif tag")
            .long_help(AUTO_ORIENT_HELP)
            .action(ArgAction::SetTrue),
        Arg::new("exposure")
            .long("exposure")
            .help("Multiply pixel values to adjust exposure, optionally with a black level (e.g. 2.0 or 1.1,0.05)")
            .long_help(EXPOSURE_HELP)
            .value_name("EXPOSURE[,BLACK]"),
        Arg::new("huerotate")
            .long("huerotate")
            .help("Hue rotate the image by certain degrees, (between 0 and 360)")
            .long_help(HUEROTATE_HELP)
            .value_parser(value_parser!(f32)),
        Arg::new("saturate")
            .long("saturate")
            .help("Adjust image saturation")
            .long_help(SATURATE_HELP)
            .allow_negative_numbers(true)
            .value_parser(value_parser!(f32)),
        Arg::new("lightness")
            .long("lightness")
            .allow_negative_numbers(true)
            .help("Adjust image brightness")
            .long_help(LIGHTNESS_HELP)
            .value_parser(value_parser!(f32)),
        Arg::new("rotate")
            .long("rotate")
            .allow_negative_numbers(false)
            .help("Rotate image by 90, 180 or 270")
            .long_help(ROTATE_HELP)
            .value_parser(value_parser!(f32)),
        Arg::new("composite")
            .long("composite")
            .help("Composite the last two loaded images (e.g. Over, Over:100,50 or Over:center)")
            .value_name("METHOD[:POSITION]")
            .long_help(COMPOSITE_HELP),
        Arg::new("blend")
            .long("blend")
            .help("Blend the last two loaded images together using an alpha value (0.0 to 1.0).")
            .long_help(BLEND_HELP)
            .action(ArgAction::Set)
            .value_parser(clap::value_parser!(f32)),
        Arg::new("append")
            .long("append")
            .help("Append the loaded images (horizontal or vertical).")
            .long_help(APPEND_HELP)
            .action(ArgAction::Set)
            .value_parser(["horizontal", "vertical"]),
        Arg::new("ssim")
            .long("ssim")
            .help("Calculate the SSIM metric between the last two loaded images.")
            .long_help(SSIM_HELP)
            .action(ArgAction::SetTrue),
        Arg::new("average")
            .long("average")
            .help("Average all currently loaded images into a single image.")
            .long_help(AVERAGE_HELP)
            .action(ArgAction::SetTrue),
        Arg::new("swap")
            .long("swap")
            .help("Swap two images in the stack")
            .action(ArgAction::Append)
            .value_names(["a", "b"])
            .value_parser(value_parser!(usize)),
        Arg::new("fx")
            .long("fx")
            .help("Apply a custom mathematical expression to every pixel.")
            .long_help(FX_HELP),
        Arg::new("smush")
            .long("smush")
            .help("Smush images together with a defined offset")
            .long_help(SMUSH_HELP)
            .value_name("OFFSET[:DIR]")
            .allow_hyphen_values(true),
        Arg::new("pad")
            .long("pad")
            .help("Add a border, e.g. 10, 10x20, 5,10,5,10, 10:replicate or 10:1.0")
            .long_help(PAD_HELP)
            .value_name("SIZE[:METHOD]"),
        Arg::new("level")
            .long("level")
            .help("Make BLACK black and WHITE white (fractions), e.g. 0.1,0.9 or 0,1,1.5 with a gamma")
            .long_help(LEVEL_HELP)
            .value_name("BLACK,WHITE[,GAMMA]")
            .allow_hyphen_values(true),
        Arg::new("inverse-level")
            .long("inverse-level")
            .help("The opposite of --level: black becomes BLACK and white WHITE, less contrast")
            .long_help(INVERSE_LEVEL_HELP)
            .value_name("BLACK,WHITE[,GAMMA]")
            .allow_hyphen_values(true),
        Arg::new("auto-level")
            .long("auto-level")
            .help("Stretch the darkest value to black and the lightest to white")
            .long_help(AUTO_LEVEL_HELP)
            .num_args(0..=1)
            .default_missing_value("together")
            .value_parser(["together", "per-channel"]),
        Arg::new("equalize")
            .long("equalize")
            .help("Histogram equalization, of the brightness or per-channel")
            .long_help(EQUALIZE_HELP)
            .num_args(0..=1)
            .default_missing_value("together")
            .value_parser(["together", "per-channel"]),
        Arg::new("roll")
            .long("roll")
            .help("Move the image X right and Y down, wrapping around")
            .long_help(ROLL_HELP)
            .value_names(["x", "y"])
            .allow_negative_numbers(true)
            .value_parser(value_parser!(i64)),
        Arg::new("splice")
            .long("splice")
            .help("Insert columns and rows of a color, e.g. 0,20,0,0 or 10,0,50,0:red")
            .long_help(SPLICE_HELP)
            .value_name("WIDTH,HEIGHT,X,Y[:COLOR]"),
        Arg::new("chop")
            .long("chop")
            .help("Remove WIDTH columns from X and HEIGHT rows from Y")
            .long_help(CHOP_HELP)
            .value_names(["width", "height", "x", "y"])
            .value_parser(value_parser!(usize)),
        Arg::new("trim")
            .long("trim")
            .help("Cut away a border that matches the corners, FUZZ from 0 (default) to 1")
            .long_help(TRIM_HELP)
            .value_name("FUZZ")
            .num_args(0..=1)
            .default_missing_value("0")
            .value_parser(value_parser!(f32)),
        Arg::new("draw")
            .long("draw")
            .help("Draw shapes, paths and text in ImageMagick's MVG language, or @file")
            .long_help(DRAW_HELP)
            .value_name("MVG|@FILE")
            .allow_hyphen_values(true),
        Arg::new("icc-transform")
            .long("icc-transform")
            .help("Convert to the ICC profile in FILE and embed it")
            .long_help(ICC_TRANSFORM_HELP)
            .value_name("FILE")
            .value_parser(value_parser!(OsString)),
        Arg::new("color-matrix")
            .long("color-matrix")
            .help("Apply a color matrix: a preset (sepia, grayscale, hue-rotate:90, ...) or 9/12/16/20 numbers")
            .long_help(COLOR_MATRIX_HELP)
            .value_name("PRESET|MATRIX|@FILE")
            .allow_hyphen_values(true),
        Arg::new("premultiply")
            .long("premultiply")
            .help("Premultiply color channels by alpha")
            .long_help(PREMULTIPLY_HELP)
            .action(ArgAction::SetTrue),
        Arg::new("unpremultiply")
            .long("unpremultiply")
            .help("Undo alpha premultiplication")
            .long_help(UNPREMULTIPLY_HELP)
            .action(ArgAction::SetTrue),
        Arg::new("linearize")
            .long("linearize")
            .help("Convert gamma encoded pixels to linear light (default transfer function: srgb)")
            .long_help(LINEARIZE_HELP)
            .value_name("TRANSFER")
            .num_args(0..=1)
            .default_missing_value("srgb"),
        Arg::new("delinearize")
            .long("delinearize")
            .help("Convert linear light pixels to gamma encoded (default transfer function: srgb)")
            .long_help(DELINEARIZE_HELP)
            .value_name("TRANSFER")
            .num_args(0..=1)
            .default_missing_value("srgb"),
        Arg::new("hsv-adjust")
            .long("hsv-adjust")
            .help("Adjust hue, saturation and lightness in one step, e.g. 30,1.2,0.9")
            .long_help(HSV_ADJUST_HELP)
            .value_name("HUE,SATURATION,LIGHTNESS")
            .allow_hyphen_values(true),
    ];
    args.sort_unstable_by(|x, y| x.get_id().cmp(y.get_id()));

    let arg_group = ArgGroup::new(GROUP)
        .args(args.iter().map(|x| x.get_id()))
        .multiple(true);

    (
        args.map(|f| as_repeatable(f.help_heading(HELP_HEADING).group(GROUP)))
            .to_vec(),
        arg_group,
    )
}

fn add_encode_options() -> (Vec<Arg>, ArgGroup) {
    static HELP_HEADING: &str = "Encode Operations";
    static GROUP: &str = "Encode operations";
    let mut args = [
        Arg::new("quality")
            .long("quality")
            .help("Encoding quality")
            .long_help(QUALITY_HELP)
            .default_value("80")
            .value_name("quality")
            .help_heading(HELP_HEADING)
            .value_parser(value_parser!(u8))
            .group(GROUP),
        Arg::new("encode-threads")
            .long("encode-threads")
            .help("Number of threads to use when encoding")
            .long_help(ENCODE_THREADS_HELP)
            .default_value("4")
            .value_parser(value_parser!(u8))
            .group(GROUP)
            .help_heading(HELP_HEADING),
        Arg::new("effort")
            .long("effort")
            .default_value("4")
            .value_name("effort")
            .value_parser(value_parser!(u8))
            .help("Effort to put into encoding")
            .long_help(EFFORT_HELP)
            .group(GROUP)
            .help_heading(HELP_HEADING),
        Arg::new("progressive")
            .long("progressive")
            .help("Encode images using progressive encoding where supported")
            .long_help(PROGRESSIVE_HELP)
            .action(ArgAction::SetTrue)
            .group(GROUP)
            .help_heading(HELP_HEADING),
        Arg::new("strip")
            .long("strip")
            .help("Strip metadata when encoding images (where supported)")
            .long_help(STRIP_HELP)
            .action(ArgAction::SetTrue)
            .group(GROUP)
            .help_heading(HELP_HEADING),
    ];
    args.sort_unstable_by(|x, y| x.get_id().cmp(y.get_id()));
    let arg_group = ArgGroup::new(GROUP)
        .args(args.iter().map(|x| x.get_id()))
        .multiple(true);
    (args.to_vec(), arg_group)
}

fn add_filters() -> (Vec<Arg>, ArgGroup) {
    static GROUP: &str = "filters";

    let mut args = [
        Arg::new("box-blur")
            .long("box-blur")
            .help("Perform a box blur")
            .value_name("radius")
            .long_help(BOX_BLUR_HELP)
            .value_parser(value_parser!(usize))
            .action(ArgAction::Append),
        Arg::new("blur")
            .long("blur")
            .help("Perform a gaussian blur")
            .value_name("sigma")
            .long_help(GAUSSIAN_BLUR_HELP)
            .value_parser(value_parser!(f32))
            .action(ArgAction::Append),
        Arg::new("sharpen")
            .long("sharpen")
            .help("Perform an unsharp mask")
            .long_help(UNSHARPEN_HELP)
            .value_names(["sigma", "threshold", "percentage"])
            .value_parser(value_parser!(f32))
            .action(ArgAction::Append),
        Arg::new("statistic")
            .long("statistic")
            .help("Replace each pixel with corresponding statistic from the neighbourhood")
            .long_help(STATISTIC_HELP)
            .value_names(["radius", "statistic"])
            .action(ArgAction::Append),
        Arg::new("mean-blur")
            .long("mean-blur")
            .help("Perform a mean blur")
            .long_help(MEAN_BLUR_HELP)
            .value_name("radius")
            .value_parser(value_parser!(usize))
            .action(ArgAction::Append),
        Arg::new("sobel")
            .long("sobel")
            .help("Perform a 3x3 sobel convolution operation")
            .long_help(SOBEL_HELP)
            .action(ArgAction::SetTrue),
        Arg::new("scharr")
            .long("scharr")
            .help("Perform a 3x3 scharr convolution operation")
            .long_help(SCHARR_HELP)
            .action(ArgAction::SetTrue),
        Arg::new("convolve")
            .long("convolve")
            .allow_negative_numbers(true)
            .help("Perform a 3x3, 5x5 or 7x7 convolution: a preset (sharpen, edge, gaussian3, ...), a kernel like 1,2,1,2,4,2,1,2,1/16, or @file")
            .long_help(CONVOLVE_HELP)
            .value_name("KERNEL")
            .num_args(1..=49)
            .action(ArgAction::Append),
        Arg::new("median-blur")
            .long("median-blur")
            .help("Perform a median blur on an image, this replaces a pixel with the median of it's neighbours")
            .long_help(MEDIAN_BLUR_HELP)
            .value_name("radius")
            .value_parser(value_parser!(usize))
            .action(ArgAction::Append),
        Arg::new("color-transform")
            .long("color-transform")
            .help("Parse the ICC chunk of an image and perform a color transform")
            .long_help(COLOR_TRANSFORM_HELP)
            .default_missing_value("rgb")
            .value_parser(PossibleValuesParser::new(["rgb", "adobe-rgb", "display-p3", "bt-2020", "dci-p3"]))
            .value_name("color-transform")
                        .action(ArgAction::Append)
        ,
        Arg::new("affine-transform")
            .long("affine-transform")
            .allow_hyphen_values(true)
            .value_names(["a", "b", "c", "d", "tx", "ty"])
            .value_parser(value_parser!(f32))
            .help("Affine transform an image")
            .long_help(AFFINE_TRANSFORM_HELP)
            .action(ArgAction::Append)
        ,
        Arg::new("bilateral")
            .long("bilateral")
            .value_name("D,COLOR,SPACE")
            .help("Apply a bilateral filter/edge smoothing (e.g., '9,75.0,75.0')")
            .long_help(BILATERAL_FILTER_HELP)
            .action(ArgAction::Append),
        Arg::new("edge")
            .long("edge")
            .help("Find edges, flat areas become black")
            .long_help(EDGE_HELP)
            .value_name("radius")
            .value_parser(value_parser!(f64)),
        Arg::new("emboss")
            .long("emboss")
            .help("Make the image look raised, e.g. 1 or 2,1.5")
            .long_help(EMBOSS_HELP)
            .value_name("RADIUS[,SIGMA]"),
        Arg::new("despeckle")
            .long("despeckle")
            .help("Reduce speckle noise while keeping edges")
            .long_help(DESPECKLE_HELP)
            .action(ArgAction::SetTrue),
        Arg::new("bilateral-blur")
            .long("bilateral-blur")
            .help("Smooth flat areas and keep edges, by brightness, e.g. 7 or 15,15,30,4")
            .long_help(BILATERAL_BLUR_HELP)
            .value_name("WIDTH[,HEIGHT[,INTENSITY,SPATIAL]]"),
        Arg::new("hald-clut")
            .long("hald-clut")
            .help("Apply a Hald-CLUT color grade using the last two loaded images.")
            .long_help(HALD_CLUT)
            .action(ArgAction::SetTrue)
    ];
    args.sort_unstable_by(|x, y| x.get_id().cmp(y.get_id()));
    let arg_group = ArgGroup::new(GROUP)
        .args(args.iter().map(|x| x.get_id()))
        .multiple(true);

    (
        args.map(|f| as_repeatable(f.help_heading(GROUP).group(GROUP)))
            .to_vec(),
        arg_group,
    )
}

fn add_image_specific_settings() -> (Vec<Arg>, ArgGroup) {
    static GROUP: &str = "Image Decoder Knobs";

    let mut args = [
        Arg::new("jpeg-grayscale")
            .long("jpeg-grayscale")
            .help("Load jpeg images as grayscale")
            .action(ArgAction::SetTrue)
            .help_heading(GROUP)
            .group(GROUP),
        Arg::new("hevc-software-decode")
            .long("hevc-software-decode")
            .help("Use zune-heic software decoder instead of apple-videotoolbox decoder on macos")
            .action(ArgAction::SetTrue)
            .help_heading(GROUP)
            .group(GROUP),
        Arg::new("png-ignore-crc")
            .long("png-ignore-crc")
            .help("Ignore CRC errors on decoding PNG images")
            .action(ArgAction::SetTrue)
            .help_heading(GROUP)
            .group(GROUP),
    ];

    let arg_group = ArgGroup::new(GROUP)
        .args(args.iter().map(|x| x.get_id()))
        .multiple(true);

    args.sort_unstable_by(|x, y| x.get_id().cmp(y.get_id()));

    (args.to_vec(), arg_group)
}

#[test]
fn verify_cli() {
    create_cmd_args().debug_assert();
}
