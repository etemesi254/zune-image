/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Compatibility tests: run the same command through ImageMagick and `zune magick`
//! and compare the results.
//!
//! The reference is ImageMagick 7 (ideally the latest release) as `magick` on the
//! PATH. Without it, or with an older ImageMagick, the comparison is skipped; set
//! `ZUNE_REQUIRE_IMAGEMAGICK=1` to fail instead, as CI does.

use std::path::{Path, PathBuf};
use std::process::Command;

use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_image::image::Image;

/// The ImageMagick version line of `magick -version`, if ImageMagick is installed,
/// e.g. "Version: ImageMagick 7.1.2-36 Q16-HDRI x86_64 ..."
fn imagemagick_version() -> Option<String> {
    let output = Command::new("magick").arg("-version").output().ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().find(|l| l.contains("ImageMagick "))?;
    output.status.success().then(|| line.trim().to_string())
}

/// The major version in a version line
fn major_version(line: &str) -> Option<u32> {
    let rest = &line[line.find("ImageMagick ")? + "ImageMagick ".len()..];
    rest.split('.').next()?.parse().ok()
}

/// The ImageMagick command to compare against: ImageMagick 7 or newer
fn imagemagick() -> Result<Vec<String>, String> {
    let version = imagemagick_version().ok_or("ImageMagick 7 (`magick`) is not installed")?;
    match major_version(&version) {
        Some(major) if major >= 7 => {
            eprintln!("comparing against {version}");
            Ok(vec!["magick".into()])
        }
        _ => Err(format!("the comparison needs ImageMagick 7 or newer, found `{version}`")),
    }
}

fn run_im(im: &[String], dir: &Path, args: &[&str]) {
    let status = Command::new(&im[0])
        .args(&im[1..])
        .args(args)
        .current_dir(dir)
        .status()
        .expect("running ImageMagick");
    assert!(status.success(), "ImageMagick failed: {args:?}");
}

/// Decode to 8 bit RGBA so outputs of different types can be compared
fn load(path: &Path) -> Image {
    let data = std::fs::read(path).unwrap_or_else(|e| panic!("reading {path:?}: {e}"));
    let mut image = Image::read(std::io::Cursor::new(data), DecoderOptions::new_cmd())
        .unwrap_or_else(|e| panic!("decoding {path:?}: {e}"));
    image.convert_depth(BitDepth::Eight).unwrap();
    image.convert_color(ColorSpace::RGBA).unwrap();
    image
}

/// Root mean square error between two images, in percent of full scale
fn rmse(a: &Image, b: &Image) -> f64 {
    let (ca, cb) = (a.channels_ref(false), b.channels_ref(false));
    let mut sum = 0.0;
    let mut n = 0usize;
    for (x, y) in ca.iter().zip(cb.iter()) {
        let (x, y) = (
            x.reinterpret_as::<u8>().unwrap(),
            y.reinterpret_as::<u8>().unwrap(),
        );
        for (p, q) in x.iter().zip(y) {
            let d = (f64::from(*p) - f64::from(*q)) / 255.0;
            sum += d * d;
            n += 1;
        }
    }
    (sum / n as f64).sqrt() * 100.0
}

/// Commands, written without the output, and the allowed RMSE in percent
#[rustfmt::skip]
const CASES: &[(&[&str], f64)] = &[
    (&["photo.png", "-flip"], 0.0),
    (&["photo.png", "-flop"], 0.0),
    (&["photo.png", "-transpose"], 0.0),
    (&["photo.png", "-transverse"], 0.0),
    (&["photo.png", "-rotate", "90"], 0.0),
    (&["photo.png", "-rotate", "-90"], 0.0),
    (&["photo.png", "-negate"], 0.0),
    // ImageMagick 7's operators change alpha too unless -channel leaves it out
    (&["alpha.png", "-negate"], 0.0),
    (&["alpha.png", "-gamma", "2.2"], 0.5),
    (&["alpha.png", "-evaluate", "multiply", "0.5"], 0.5),
    (&["alpha.png", "-fx", "u*0.5"], 0.5),
    (&["alpha.png", "-normalize"], 0.5),
    (&["alpha.png", "-sepia-tone", "80%"], 3.0),
    (&["alpha.png", "-statistic", "Mean", "5x5"], 0.0),
    // -channel
    (&["photo.png", "-channel", "R", "-negate"], 0.0),
    (&["photo.png", "-channel", "0,2", "-negate"], 0.0),
    (&["photo.png", "-channel", "RGB,sync", "-negate"], 0.0),
    (&["alpha.png", "-channel", "A", "-negate"], 0.0),
    (&["alpha.png", "-channel", "RGBA", "-negate"], 0.0),
    (&["alpha.png", "-channel", "RGB", "-negate"], 0.0),
    (&["alpha.png", "-channel", "RGB", "-gamma", "2.2"], 0.5),
    (&["photo.png", "-channel", "R", "-negate", "+channel", "-negate"], 0.0),
    (&["photo.png", "-channel", "GB", "-blur", "0x2"], 1.0),
    (&["photo.png", "-channel", "R", "-threshold", "50%"], 1.0),
    (&["photo.png", "-channel", "B", "-gamma", "2.2"], 0.5),
    (&["photo.png", "-channel", "R", "-evaluate", "multiply", "0.5"], 0.5),
    (&["photo.png", "-channel", "G", "-fx", "r"], 0.5),
    (&["photo.png", "-channel", "R", "-statistic", "Maximum", "3x3"], 0.0),
    (&["photo.png", "-channel", "R", "-flip"], 0.0),
    (&["photo.png", "-alpha", "set", "-channel", "A", "-fx", "i/w", "+channel"], 0.5),
    (&["photo.png", "-alpha", "set", "-channel", "A", "-evaluate", "set", "70%", "+channel"], 0.5),
    (&["photo.png", "-resize", "50%"], 2.0),
    (&["photo.png", "-resize", "150%"], 2.0),
    (&["photo.png", "-resize", "200x200"], 2.0),
    (&["photo.png", "-resize", "200x200!"], 2.0),
    (&["photo.png", "-resize", "200x200^"], 2.0),
    (&["photo.png", "-thumbnail", "100x100"], 2.5),
    (&["photo.png", "-crop", "100x80+10+20"], 0.0),
    (&["photo.png", "-gravity", "center", "-crop", "100x80+0+0"], 0.0),
    (&["photo.png", "-gravity", "southeast", "-crop", "50x50+10+10"], 0.0),
    (&["photo.png", "-crop", "100x80+350+450"], 0.0),
    (&["photo.png", "-blur", "0x2"], 1.0),
    (&["photo.png", "-sharpen", "0x1"], 1.5),
    (&["photo.png", "-unsharp", "0x2+1.5+0.02"], 1.5),
    (&["photo.png", "-median", "3"], 0.0),
    (&["photo.png", "-statistic", "Maximum", "3x3"], 0.0),
    (&["photo.png", "-statistic", "Mean", "5x5"], 0.0),
    (&["photo.png", "-modulate", "120,80"], 2.0),
    (&["photo.png", "-modulate", "100,100,150"], 3.0),
    (&["photo.png", "-gamma", "2.2"], 0.5),
    (&["photo.png", "-threshold", "50%"], 1.0),
    (&["alpha.png", "-threshold", "40%"], 1.0),
    (&["photo.png", "-colorspace", "Gray"], 0.5),
    (&["alpha.png", "-colorspace", "Gray"], 0.5),
    (&["photo.png", "-colorspace", "RGB"], 0.5),
    (&["photo.png", "-border", "10"], 0.0),
    (&["photo.png", "-bordercolor", "red", "-border", "5x15"], 0.0),
    (&["photo.png", "-background", "red", "-gravity", "center", "-extent", "500x400"], 0.0),
    (&["photo.png", "-gravity", "center", "-extent", "200x200"], 0.0),
    (&["photo.png", "-background", "blue", "-extent", "300x600+10+20"], 0.0),
    (&["alpha.png", "-background", "none", "-gravity", "south", "-extent", "450x520"], 1.0),
    (&["photo.png", "small.png", "-append"], 0.0),
    (&["photo.png", "small.png", "-gravity", "center", "+append"], 0.0),
    (&["photo.png", "small.png", "-background", "red", "+smush", "15"], 0.0),
    (&["photo.png", "small.png", "-smush", "-10"], 0.0),
    (&["alpha.png", "logo.png", "-background", "none", "-append"], 0.0),
    (&["photo.png", "(", "photo.png", "-flip", ")", "+append"], 0.0),
    (&["photo.png", "(", "+clone", "-flop", ")", "+append"], 0.0),
    (&["photo.png", "small.png", "+swap", "+append"], 0.0),
    (&["photo.png", "small.png", "photo.png", "-delete", "1", "+append"], 0.0),
    (&["photo.png", "-duplicate", "2", "+append"], 0.0),
    (&["photo.png", "(", "photo.png", "-negate", ")", "-evaluate-sequence", "mean"], 1.0),
    (&["photo.png", "logo.png", "-composite"], 0.5),
    (&["photo.png", "logo.png", "-gravity", "southeast", "-geometry", "+10+20", "-composite"], 0.5),
    (&["photo.png", "logo.png", "-geometry", "-30-20", "-composite"], 0.5),
    (&["photo.png", "logo.png", "-compose", "Multiply", "-composite"], 1.0),
    (&["photo.png", "hald.png", "-hald-clut"], 0.5),
    (&["photo.png", "-convolve", "1,2,1,2,4,2,1,2,1"], 0.5),
    (&["photo.png", "-convolve", "-1,-1,-1,-1,8,-1,-1,-1,-1"], 0.5),
    (&["photo.png", "-color-matrix", "0 0 1 0 1 0 1 0 0"], 0.0),
    (&["photo.png", "-fx", "1-u"], 0.5),
    (&["photo.png", "-alpha", "set"], 0.0),
    (&["alpha.png", "-alpha", "off"], 0.0),
    (&["-size", "120x80", "xc:red"], 0.0),
    (&["-size", "40x30", "xc:none"], 0.0),
    (&["-size", "400x500", "xc:white", "photo.png", "-gravity", "center", "-composite"], 0.0),
    (&["alpha.png", "-background", "red", "-flatten"], 0.5),
    (&["photo.png", "logo.png", "-flatten"], 0.5),
    (&["alpha.png", "-background", "navy", "-alpha", "remove"], 0.5),
    (&["alpha.png", "-alpha", "opaque"], 0.0),
    (&["alpha.png", "-alpha", "extract"], 1.0),
    // -draw. Edges differ: tiny-skia antialiases by area coverage, ImageMagick by distance
    (&["photo.png", "-draw", "rectangle 20,30 200,150"], 0.0),
    (&["photo.png", "-fill", "red", "-draw", "circle 100,100 100,40"], 0.6),
    (&["photo.png", "-fill", "rgba(0,80,200,0.4)", "-draw", "ellipse 150,150 90,40 0,360"], 0.5),
    (&["alpha.png", "-fill", "lime", "-draw", "polygon 10,10 250,60 90,300"], 1.0),
    (&["photo.png", "-colorspace", "Gray", "-fill", "red", "-draw", "roundrectangle 5.5,8 200,190 30,10"], 0.5),
    (&["photo.png", "-fill", "navy", "-draw", "rectangle 0,0 50,50 circle 90,90 90,50"], 0.5),
    (&["photo.png", "-fill", "red", "-draw", "circle 0,0 60,0"], 0.5),
    (&["photo.png", "-fill", "yellow", "-stroke", "blue", "-strokewidth", "5", "-draw", "rectangle 20,30 200,150"], 1.0),
    (&["photo.png", "-draw", "stroke black stroke-width 14 stroke-linecap round line 20,20 150,30 stroke-linecap square line 20,60 150,70"], 1.5),
    (&["photo.png", "-draw", "fill none stroke red stroke-width 5 stroke-dasharray 20 10 polyline 10,20 190,20 190,300"], 1.0),
    (&["photo.png", "-draw", "fill none stroke lime stroke-width 3 arc 20,20 150,120 30,240 bezier 20,120 40,10 60,140 120,10 150,130"], 1.0),
    (&["photo.png", "-draw", "fill lightblue stroke navy path 'M 40,75 A 50,30 20 1 1 140,75 A 20,20 0 0 0 40,75 Z m 40,-15 h 20 v 20 h -20 z'"], 1.0),
    (&["photo.png", "-draw", "translate 100,70 rotate 30 skewX 10 fill green stroke black stroke-width 3 rectangle -40,-20 40,20"], 1.0),
    (&["photo.png", "-draw", "fill red fill-opacity 50% rectangle 10,10 80,80 fill blue fill-opacity 0.3 rectangle 60,60 150,150"], 0.1),
    (&["photo.png", "-draw", "push graphic-context translate 50,50 fill red rectangle 0,0 30,30 pop graphic-context rectangle 0,0 30,30"], 0.0),
    (&["photo.png", "-draw", "fill lime color 5,5 point point 9,9 fill red color 5,5 replace"], 0.0),
    (&["framed.png", "-fill", "lime", "-draw", "color 1,1 floodfill"], 0.0),
    (&["framed.png", "-bordercolor", "white", "-fill", "lime", "-draw", "color 1,1 filltoborder"], 0.0),
    (&["framed.png", "-fill", "none", "-draw", "alpha 1,1 floodfill"], 0.0),
    (&["framed.png", "-fuzz", "30%", "-fill", "lime", "-opaque", "white"], 0.0),
    // a few pixels are right at the limit
    (&["photo.png", "-fuzz", "20%", "-fill", "lime", "-floodfill", "+200+200", "white"], 0.0),
    (&["photo.png", "-fuzz", "20%", "-fill", "lime", "-draw", "color 200,200 floodfill"], 0.5),
    (&["photo.png", "-fuzz", "20%", "-bordercolor", "black", "-fill", "lime", "-draw", "color 200,200 filltoborder"], 0.0),
    (&["photo.png", "-fuzz", "20%", "-transparent", "black"], 0.5),
    (&["alpha.png", "-fuzz", "20%", "-fill", "lime", "-draw", "color 200,200 replace"], 0.5),
    (&["framed.png", "-transparent", "white"], 0.0),
    (&["framed.png", "-fill", "lime", "-floodfill", "+1+1", "#336699"], 0.0),
    (&["framed.png", "-fill", "lime", "+floodfill", "+1+1", "white"], 0.0),
    (&["photo.png", "-draw", "push pattern p 0,0 20,20 fill red rectangle 0,0 9,9 pop pattern fill url(#p) rectangle 20,20 150,120"], 0.5),
    (&["photo.png", "-draw", "push gradient g linear 0,0 0,99 stop-color red 0 stop-color yellow 0.3 stop-color blue 1 pop gradient fill url(#g) rectangle 20,20 120,119"], 0.0),
    (&["photo.png", "-draw", "push clip-path \"c\" push graphic-context circle 100,70 100,20 pop graphic-context pop clip-path push graphic-context clip-path \"c\" fill red rectangle 0,0 110,150 pop graphic-context"], 0.5),
    (&["photo.png", "-channel", "G", "-fill", "red", "-draw", "rectangle 20,30 200,150"], 0.0),
    (&["-size", "128x128", "xc:green", "-alpha", "Set", "(", "-size", "128x128", "xc:none", "-fill", "white",
       "-draw", "roundrectangle 0,0 127,127 20,20", ")", "-compose", "DstIn", "-composite"], 1.0),
    (&["framed.png", "-trim"], 0.0),
    (&["alpha.png", "-trim"], 0.0),
    (&["noisy.png", "-fuzz", "25%", "-trim"], 0.0),
    (&["photo.png", "-sample", "50%"], 0.0),
    (&["photo.png", "-sample", "123x77!"], 0.0),
    (&["photo.png", "-sample", "150%"], 0.0),
    (&["photo.png", "-scale", "50%"], 2.0),
    (&["photo.png", "-scale", "300%"], 0.0),
    (&["photo.png", "-evaluate", "add", "10%"], 0.5),
    (&["photo.png", "-evaluate", "multiply", "1.3"], 0.5),
    (&["photo.png", "-evaluate", "pow", "0.5"], 0.5),
    (&["photo.png", "-evaluate", "max", "40%"], 0.5),
    (&["photo.png", "-normalize"], 0.5),
    (&["photo.png", "-contrast-stretch", "5%x3%"], 0.5),
    (&["photo.png", "-sepia-tone", "80%"], 3.0),
    // filters ported from ImageMagick
    (&["photo.png", "-edge", "1"], 0.0),
    (&["photo.png", "-edge", "0"], 0.0),
    (&["photo.png", "-emboss", "1"], 1.0),
    (&["photo.png", "-emboss", "0x2"], 1.0),
    (&["photo.png", "-equalize"], 0.7),
    (&["alpha.png", "-equalize"], 0.7),
    (&["photo.png", "-channel", "R", "-equalize"], 0.0),
    (&["photo.png", "-despeckle"], 0.0),
    (&["alpha.png", "-despeckle"], 0.0),
    (&["photo.png", "-bilateral-blur", "5x3"], 0.1),
    (&["photo.png", "-bilateral-blur", "7x7+20+3"], 0.1),
    // large windows use layers of brightness
    (&["photo.png", "-bilateral-blur", "31"], 0.4),
    (&["photo.png", "-level", "10%,90%,1.6"], 0.0),
    (&["photo.png", "+level", "10%,90%,0.7"], 0.0),
    (&["photo.png", "-level", "5000,50000"], 0.0),
    (&["alpha.png", "-channel", "A", "-level", "30%,70%"], 0.0),
    (&["photo.png", "-auto-level"], 0.0),
    (&["photo.png", "-channel", "R", "-auto-level"], 0.0),
    // moving pixels
    (&["photo.png", "-roll", "+100-33"], 0.0),
    (&["photo.png", "-roll", "+50%+10%"], 0.0),
    (&["photo.png", "-shave", "10x20"], 0.0),
    (&["photo.png", "-shave", "5%x0"], 0.0),
    // too large: ImageMagick warns and keeps the image
    (&["photo.png", "-shave", "300"], 0.0),
    (&["photo.png", "-chop", "500x1"], 0.0),
    (&["photo.png", "-chop", "20x10+30+40"], 0.0),
    (&["photo.png", "-gravity", "center", "-chop", "50%x10%+20-30"], 0.0),
    (&["photo.png", "-chop", "30x20-10-5"], 0.0),
    (&["photo.png", "-splice", "20x10+30+40"], 0.0),
    (&["photo.png", "-background", "red", "-gravity", "center", "-splice", "21x11"], 0.0),
    (&["photo.png", "-background", "blue", "-gravity", "west", "-splice", "10x10+5+5"], 0.0),
    (&["alpha.png", "-background", "none", "-gravity", "southeast", "-splice", "7x9"], 0.0),
    // a line through the middle gray
    (&["photo.png", "-brightness-contrast", "20"], 0.0),
    (&["photo.png", "-brightness-contrast", "-10x30"], 0.0),
    (&["photo.png", "-brightness-contrast", "0x-50"], 0.0),
    (&["photo.png", "-depth", "16", "-brightness-contrast", "15x25"], 0.1),
    (&["alpha.png", "-brightness-contrast", "15x25"], 0.1),
    (&["photo.png", "-channel", "R", "-brightness-contrast", "30x20"], 0.1),
    // bilinear in linear light, so antialiased edges differ
    (&["photo.png", "-virtual-pixel", "background", "-background", "black", "-filter", "point", "-interpolate", "bilinear", "-distort", "SRT", "30"], 1.0),
    (&["photo.png", "-virtual-pixel", "background", "-background", "black", "-filter", "point", "-interpolate", "bilinear", "-distort", "SRT", "50,60,0.8,-20"], 1.0),
    (&["photo.png", "-virtual-pixel", "background", "-background", "white", "-filter", "point", "-interpolate", "bilinear", "-distort", "AffineProjection", "1,0.2,0.3,1,10,-5"], 2.0),
    (&["alpha.png", "-virtual-pixel", "transparent", "-filter", "point", "-interpolate", "bilinear", "-distort", "SRT", "1.3,10"], 1.0),
    (&["photo.png", "(", "photo.png", "-negate", ")", "-compose", "blend", "-define", "compose:args=30", "-composite"], 0.0),
    (&["photo.png", "(", "photo.png", "-flop", ")", "-compose", "blend", "-define", "compose:args=70x30", "-composite"], 0.1),
];

#[test]
fn reads_imagemagick_versions() {
    assert_eq!(major_version("Version: ImageMagick 7.1.2-36 Q16-HDRI x86_64"), Some(7));
    assert_eq!(major_version("Version: ImageMagick 6.9.12-98 Q16 x86_64"), Some(6));
    assert_eq!(major_version("Version: something else"), None);
}

/// Operators that change the image's shape act on every channel, whatever
/// `-channel` says. (ImageMagick 7's resize leaves the channels outside the mask in
/// an undefined state, so this is not compared against it.)
#[test]
fn shape_operators_ignore_the_channel_mask() {
    let dir = std::env::temp_dir().join(format!("zune-magick-shape-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("in.png");
    let image = Image::from_fn::<u8, _>(32, 24, ColorSpace::RGB, |y, x, px| {
        px[0] = (x * 8) as u8;
        px[1] = (y * 10) as u8;
        px[2] = ((x + y) * 4) as u8;
    });
    image.save(&src).unwrap();
    let src = src.to_string_lossy().into_owned();
    for op in [&["-resize", "50%"][..], &["-rotate", "90"], &["-crop", "10x10+2+3"]] {
        let run = |name: &str, channel: bool| {
            let out = dir.join(name).to_string_lossy().into_owned();
            let mut args = vec![src.clone()];
            if channel {
                args.extend(["-channel".to_string(), "R".to_string()]);
            }
            args.extend(op.iter().map(|a| a.to_string()));
            args.push(out.clone());
            super::run(&args).unwrap();
            load(Path::new(&out))
        };
        let (plain, masked) = (run("plain.png", false), run("masked.png", true));
        assert_eq!(plain.dimensions(), masked.dimensions(), "{op:?}");
        assert_eq!(rmse(&plain, &masked), 0.0, "{op:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A rounded card as premultiplied BGRA
#[test]
fn writes_premultiplied_bgra() {
    let dir = std::env::temp_dir().join(format!("zune-magick-bgra-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = dir.join("img.bgra");
    let output = format!("BGRA:{}", out.display());
    let args = [
        "-size", "128x128", "xc:green", "-alpha", "Set", "(", "-size", "128x128", "xc:none",
        "-fill", "white", "-draw", "roundrectangle 0,0 127,127 20,20", ")", "-compose", "DstIn",
        "-composite", "-alpha", "Associate", "-depth", "8", &output,
    ];
    super::run(&args.map(String::from)).unwrap();
    let data = std::fs::read(&out).unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(data.len(), 128 * 128 * 4);
    let pixel = |x: usize, y: usize| &data[(y * 128 + x) * 4..][..4];
    assert_eq!(pixel(0, 0), [0, 0, 0, 0]);
    assert_eq!(pixel(64, 64), [0, 128, 0, 255]);
    // the straight edges are not blurred
    assert_eq!((pixel(64, 0)[3], pixel(127, 64)[3]), (255, 255));
    // the round ones are, with the green multiplied by alpha
    let partial: Vec<&[u8]> = data.chunks_exact(4).filter(|p| !matches!(p[3], 0 | 255)).collect();
    assert!(!partial.is_empty());
    for p in partial {
        let green = (128.0 * f32::from(p[3]) / 255.0).round() as u8;
        assert!((p[0], p[2]) == (0, 0) && p[1].abs_diff(green) <= 1, "{p:?}");
    }
}

#[test]
fn raw_output_order_and_depth() {
    let dir = std::env::temp_dir().join(format!("zune-magick-raw-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, depth: &str| {
        let out = dir.join(name);
        let args = ["-size", "1x1", "xc:rgb(10,20,30)", "-depth", depth, &out.to_string_lossy()];
        super::run(&args.map(String::from)).unwrap();
        std::fs::read(out).unwrap()
    };
    assert_eq!(write("a.rgb", "8"), [10, 20, 30]);
    assert_eq!(write("a.bgr", "8"), [30, 20, 10]);
    assert_eq!(write("a.rgba", "8"), [10, 20, 30, 255]);
    assert_eq!(write("a.bgra", "8"), [30, 20, 10, 255]);
    assert_eq!(write("a.gray", "8").len(), 1);
    // both bytes of a sample are equal, 10 is 0x0A0A in 16 bits
    assert_eq!(write("b.rgb", "16"), [10, 10, 20, 20, 30, 30]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reports_bad_draw_primitives() {
    for primitive in ["cube 0,0 5,5", "rectangle 0,0 5", "circle 1,1 nan,2", "line 0,0"] {
        let args = ["-size", "9x9", "xc:red", "-draw", primitive, "out.png"];
        let err = super::run(&args.map(String::from)).unwrap_err();
        assert!(err.contains("-draw"), "{err}");
    }
}

/// A font file both programs can read
fn font_file() -> Option<String> {
    let folders =
        ["/usr/share/fonts", "/usr/local/share/fonts", "/Library/Fonts", "/System/Library/Fonts"];
    let mut stack: Vec<PathBuf> = folders.iter().map(PathBuf::from).collect();
    let mut found = vec![];
    while let Some(folder) = stack.pop() {
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                found.push(path.to_string_lossy().into_owned());
            }
        }
    }
    ["/DejaVuSans.ttf", "/LiberationSans-Regular.ttf", "/Arial.ttf"]
        .iter()
        .find_map(|name| found.iter().find(|file| file.ends_with(name)).cloned())
}

#[test]
fn matches_imagemagick() {
    let im = match imagemagick() {
        Ok(im) => im,
        Err(reason) => {
            if std::env::var("ZUNE_REQUIRE_IMAGEMAGICK").is_ok() {
                panic!("{reason}");
            }
            eprintln!("skipping ImageMagick compatibility tests: {reason}");
            return;
        }
    };

    let dir: PathBuf =
        std::env::temp_dir().join(format!("zune-magick-compat-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-images/jpeg/2029.jpg");
    let source = source.to_str().unwrap();

    // inputs: a photo, the photo with an alpha gradient, a small semi transparent
    // overlay, a small square image and an identity Hald CLUT
    run_im(&im, &dir, &[source, "photo.png"]);
    run_im(
        &im,
        &dir,
        &[
            "photo.png",
            "-alpha",
            "set",
            "-channel",
            "A",
            "-fx",
            "i/w",
            "+channel",
            "alpha.png",
        ],
    );
    run_im(
        &im,
        &dir,
        &[
            "-size",
            "80x60",
            "gradient:red-blue",
            "-alpha",
            "set",
            "-channel",
            "A",
            "-evaluate",
            "set",
            "70%",
            "+channel",
            "logo.png",
        ],
    );
    run_im(&im, &dir, &["photo.png", "-resize", "64x64!", "small.png"]);
    run_im(&im, &dir, &["hald:8", "hald.png"]);
    // a photo inside two borders, and inside a noisy border for -fuzz
    run_im(
        &im,
        &dir,
        &[
            "photo.png",
            "-bordercolor",
            "white",
            "-border",
            "25",
            "-bordercolor",
            "#336699",
            "-border",
            "10",
            "framed.png",
        ],
    );
    run_im(
        &im,
        &dir,
        &[
            "photo.png",
            "-bordercolor",
            "white",
            "-border",
            "30",
            "-seed",
            "1",
            "-attenuate",
            "0.15",
            "+noise",
            "Uniform",
            "noisy.png",
        ],
    );

    // these need a font that both programs find
    let mut cases: Vec<(Vec<&str>, f64)> = vec![];
    let font = font_file();
    if let Some(font) = &font {
        // glyphs are not hinted here
        for text in [
            &["-pointsize", "24", "-draw", "text 10,40 'Hello, World'"][..],
            &["-pointsize", "24", "-gravity", "southeast", "-annotate", "+10+5", "Two\\nlines"],
            &["-pointsize", "40", "-gravity", "center", "-annotate", "30x30+0+0", "Text"],
            &["-pointsize", "40", "-fill", "white", "-stroke", "red", "-annotate", "+9+90", "Text"],
            &["-pointsize", "30", "-undercolor", "blue", "-kerning", "5", "-annotate", "+9+90", "Text"],
        ] {
            cases.push(([&["photo.png", "-font", font], text].concat(), 2.0));
        }
    } else {
        eprintln!("skipping the comparison of text: no font is installed");
    }
    // the extension alone is not enough for ImageMagick
    std::fs::write(
        dir.join("drawing.mvg"),
        "viewbox 10 0 118 90\nfill tomato stroke navy stroke-width 3 circle 50,40 50,12",
    )
    .unwrap();
    std::fs::write(dir.join("plain.mvg"), "circle 30,30 30,10").unwrap();
    for args in [
        &["mvg:drawing.mvg"][..],
        &["-size", "70x50", "mvg:drawing.mvg"],
        &["-density", "40", "mvg:drawing.mvg"],
        &["-density", "150", "-size", "60x61", "mvg:drawing.mvg"],
        &["-size", "60x60", "-fill", "red", "-stroke", "blue", "-background", "yellow", "mvg:plain.mvg"],
        &["photo.png", "mvg:drawing.mvg", "-gravity", "center", "-composite"],
    ] {
        cases.push((args.to_vec(), 4.0));
    }
    cases.extend(CASES.iter().map(|(args, tolerance)| (args.to_vec(), *tolerance)));

    let mut failures = vec![];
    for (args, tolerance) in &cases {
        let mut im_args: Vec<&str> = args.to_vec();
        im_args.push("expected.png");
        run_im(&im, &dir, &im_args);

        let out = dir.join("actual.png");
        let zune_args: Vec<String> = args
            .iter()
            .map(|a| {
                let (prefix, name) = match a.strip_prefix("mvg:") {
                    Some(name) => ("mvg:", name),
                    None => ("", *a),
                };
                let p = dir.join(name);
                if p.exists() {
                    format!("{prefix}{}", p.display())
                } else {
                    a.to_string()
                }
            })
            .chain([out.to_string_lossy().into_owned()])
            .collect();
        if let Err(e) = super::run(&zune_args) {
            failures.push(format!("{args:?}: zune failed: {e}"));
            continue;
        }

        let (expected, actual) = (load(&dir.join("expected.png")), load(&out));
        if expected.dimensions() != actual.dimensions() {
            failures.push(format!(
                "{args:?}: size {:?}, ImageMagick gives {:?}",
                actual.dimensions(),
                expected.dimensions()
            ));
            continue;
        }
        let err = rmse(&expected, &actual);
        if err > *tolerance {
            failures.push(format!("{args:?}: rmse {err:.2}% is above {tolerance}%"));
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        failures.is_empty(),
        "differences from ImageMagick:\n{}",
        failures.join("\n")
    );
}

#[test]
fn mogrify_writes_next_to_or_into_path() {
    let dir = std::env::temp_dir().join(format!("zune-mogrify-{}", std::process::id()));
    let out = dir.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let src = dir.join("a.png");
    let image = Image::fill(100_u8, ColorSpace::RGB, 40, 20);
    let mut file = std::fs::File::create(&src).unwrap();
    image
        .encode(zune_image::codecs::ImageFormat::PNG, &mut file)
        .unwrap();
    drop(file);

    let s = |x: &Path| x.to_string_lossy().into_owned();
    // to another format and folder: the source is kept
    super::run(
        &[
            "mogrify",
            "-format",
            "jpg",
            "-path",
            &s(&out),
            "-resize",
            "50%",
            &s(&src),
        ]
        .map(String::from),
    )
    .unwrap();
    assert_eq!(load(&out.join("a.jpg")).dimensions(), (20, 10));
    assert_eq!(load(&src).dimensions(), (40, 20));

    // in place
    super::run(&["mogrify", "-rotate", "90", &s(&src)].map(String::from)).unwrap();
    assert_eq!(load(&src).dimensions(), (20, 40));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn reads_drawings() {
    let dir = std::env::temp_dir().join(format!("zune-magick-mvg-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
    let write = |name: &str, source: &[u8]| std::fs::write(dir.join(name), source).unwrap();
    write("a.mvg", b"viewbox 0 0 40 30\nfill red rectangle 0,0 9,9");
    write("a.txt", b"viewbox 0 0 40 30\nfill red rectangle 0,0 9,9");
    write("no-size.mvg", b"fill red rectangle 0,0 9,9");
    write("image.mvg", b"viewbox 0 0 9 9\nimage over 0,0 0,0 a.png");
    write("not-text.mvg", &[0xff, 0xfe]);
    let run = |args: &[&str]| {
        let out = path("out.png");
        let args: Vec<String> = args.iter().map(|a| a.to_string()).chain([out.clone()]).collect();
        super::run(&args).map(|_| load(Path::new(&out)))
    };

    let mvg = path("a.mvg");
    for args in [&[mvg.as_str()][..], &[&format!("mvg:{}", path("a.txt"))], &[&format!("MVG:{mvg}")]] {
        assert_eq!(run(args).unwrap().dimensions(), (40, 30), "{args:?}");
    }
    assert_eq!(run(&["-size", "7x5", &mvg]).unwrap().dimensions(), (7, 5));
    assert_eq!(run(&["-density", "192", &mvg]).unwrap().dimensions(), (80, 60));

    for (name, error) in [
        ("no-size.mvg", "viewbox"),
        ("image.mvg", "can't load images"),
        ("not-text.mvg", "UTF-8"),
        ("missing.mvg", "unable to open"),
    ] {
        let err = run(&[&path(name)]).err().unwrap();
        assert!(err.contains(error), "{name}: {err}");
    }
    // they can't be written, and stay as they are
    assert!(super::run(&["mogrify", "-flip", &mvg].map(String::from)).is_err());
    assert!(std::fs::read(&mvg).unwrap().starts_with(b"viewbox"));

    let _ = std::fs::remove_dir_all(&dir);
}

/// What a command writes to `info:`, through a file
fn info(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = dir.join("info.txt");
    let _ = std::fs::remove_file(&out);
    let args: Vec<String> = args
        .iter()
        .map(|a| {
            let p = dir.join(a);
            if p.exists() { p.to_string_lossy().into_owned() } else { a.to_string() }
        })
        .chain([format!("info:{}", out.display())])
        .collect();
    super::run(&args)?;
    Ok(std::fs::read_to_string(&out).unwrap())
}

#[test]
fn formats_and_animations() {
    let dir = std::env::temp_dir().join(format!("zune-magick-format-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let small = dir.join("small.png");
    let s = |p: &Path| p.to_string_lossy().into_owned();
    super::run(&["-size", "4x3", "xc:red", &s(&small)].map(String::from)).unwrap();

    let line = info(&dir, &["small.png"]).unwrap();
    assert!(line.starts_with(&format!("{} PNG 4x3 4x3+0+0 8-bit TrueColor sRGB ", s(&small))), "{line}");
    let text = info(&dir, &["small.png", "-format", "%wx%h %m %e %t %[fx:w*h/2] %[fx:mean] %[pixel:p{0,0}] %[hex:p{1,1}] %%\\n"]);
    assert_eq!(text.unwrap(), "4x3 PNG png small 6 0.333333 srgb(255,0,0) FF0000 %\n");
    let text = info(&dir, &["-size", "2x2", "xc:none", "-format", "%[fx:mean.a] %[fx:-2^2] %[fx:w>1?7:8] %[fx:mod(7,3)] %[fx:1e-7]"]);
    assert_eq!(text.unwrap(), "0 -4 7 1 1e-07");
    for bad in ["%[fx:w+]", "%[nonsense]", "%[fx:"] {
        assert!(info(&dir, &["small.png", "-format", bad]).is_err(), "{bad}");
    }

    // an animation, with delays for the images read after -delay
    let gif = s(&dir.join("anim.gif"));
    let args = ["-delay", "20", &s(&small), &s(&small), "-negate", "-delay", "5x10", &s(&small), "-loop", "3", &gif];
    super::run(&args.map(String::from)).unwrap();
    assert_eq!(info(&dir, &["anim.gif", "-format", "%T %s %n|"]).unwrap(), "20 0 3|20 1 3|50 2 3|");
    let image = load(&dir.join("anim.gif"));
    assert_eq!((image.frames_ref().len(), image.metadata().loop_count()), (3, Some(3)));
    // numbered names
    super::run(&["anim.gif", "frame%02d.png"].map(|a| s(&dir.join(a)))).unwrap();
    assert!(dir.join("frame02.png").exists());
    // the frames must have the same size
    let tall = s(&dir.join("tall.png"));
    super::run(&["-size", "4x9", "xc:blue", &tall].map(String::from)).unwrap();
    assert!(super::run(&[s(&small), tall, gif]).is_err());

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn formats_match_imagemagick() {
    let im = match imagemagick() {
        Ok(im) => im,
        Err(reason) => {
            if std::env::var("ZUNE_REQUIRE_IMAGEMAGICK").is_ok() {
                panic!("{reason}");
            }
            eprintln!("skipping the ImageMagick comparison of escapes: {reason}");
            return;
        }
    };
    let dir = std::env::temp_dir().join(format!("zune-magick-escapes-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-images/jpeg/2029.jpg");
    run_im(&im, &dir, &[source.to_str().unwrap(), "photo.png"]);
    run_im(&im, &dir, &["photo.png", "-alpha", "set", "-channel", "A", "-fx", "i/w", "+channel", "alpha.png"]);
    run_im(&im, &dir, &["photo.png", "-colorspace", "gray", "gray.png"]);
    run_im(&im, &dir, &["-delay", "30", "photo.png", "-resize", "20x20!", "(", "+clone", "-negate", ")", "anim.gif"]);

    let formats = [
        "%w|%h|%g|%G|%m|%f|%e|%t|%b|%B|%n|%p|%s|%z|%q|%x|%X|%O|%P|%T|%A|%D|%%",
        "%[mean] %[standard-deviation] %[median] %[min] %[max] %[colors] %[type] %[opaque] %[channels]",
        "%[fx:mean] %[fx:standard_deviation] %[fx:mean.r] %[fx:maxima.r] %[fx:median] %[fx:w/h]",
        "%[fx:p{10,20}.g] %[fx:luma] %[fx:2^10] %[fx:-2^2] %[fx:int(w/7)] %[fx:hypot(3,4)] %[fx:QuantumRange]",
        "%[pixel:p{10,20}] %[hex:p{10,20}]",
    ];
    let mut failures = vec![];
    for file in ["photo.png", "alpha.png", "gray.png", "anim.gif"] {
        for format in formats {
            let format = format!("{format}\\n");
            let expected = Command::new(&im[0])
                .args(&im[1..])
                .args([file, "-format", &format, "info:"])
                .current_dir(&dir)
                .output()
                .unwrap();
            // ImageMagick on Windows writes CRLF line endings; zune uses LF. Strip CR on
            // both sides so the comparison is line-ending agnostic.
            let expected = String::from_utf8_lossy(&expected.stdout)
                .replace(&*dir.to_string_lossy(), "")
                .replace('\r', "");
            let actual = info(&dir, &[file, "-format", &format]).unwrap_or_else(|e| e);
            let actual = actual.replace(&format!("{}/", dir.display()), "").replace('\r', "");
            if expected != actual {
                failures.push(format!("{file} {format}\n  ImageMagick: {expected}\n  zune:        {actual}"));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(failures.is_empty(), "differences from ImageMagick:\n{}", failures.join("\n"));
}

#[test]
fn reports_unsupported_options() {
    let args: Vec<String> = ["in.png", "-morphology", "Convolve", "Sobel", "out.png"]
        .map(String::from)
        .to_vec();
    let err = super::run(&args).unwrap_err();
    assert!(err.contains("-morphology"), "{err}");
}

#[test]
fn zune_operators_and_compare() {
    let dir = std::env::temp_dir().join(format!("zune-magick-ops-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let photo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../test-images/jpeg/2029.jpg");
    let photo = photo.to_str().unwrap().to_string();
    let out = dir.join("out.png");
    let out = out.to_str().unwrap();
    for op in [
        &["-zune-bilateral", "9,75,75"][..],
        &["-zune-box-blur", "3"],
        &["-zune-brighten", "0.2"],
        &["-zune-contrast", "40"],
        &["-zune-exposure", "1.5,0.05"],
        &["-zune-mirror", "East"],
        &["-zune-sobel"],
        &["-zune-scharr"],
        &["-zune-color-transform", "Display-P3"],
        &["-channel", "G", "-zune-brighten", "0.5"],
    ] {
        let mut args = vec![photo.clone()];
        args.extend(op.iter().map(|x| x.to_string()));
        args.push(out.to_string());
        super::run(&args).unwrap_or_else(|e| panic!("{op:?}: {e}"));
        assert_eq!(load(Path::new(out)).dimensions(), (388, 477), "{op:?}");
    }
    let bad = super::run(&[photo.clone(), "-zune-mirror".into(), "up".into(), out.into()]);
    assert!(bad.unwrap_err().contains("North"));

    let blurred = dir.join("blurred.png").to_str().unwrap().to_string();
    super::run(&[photo.clone(), "-blur".into(), "0x1".into(), blurred.clone()]).unwrap();
    let args = |files: &[&str]| -> Vec<String> {
        ["-metric", "SSIM"].iter().chain(files).map(|x| x.to_string()).collect()
    };
    assert_eq!(super::compare(&args(&[&photo, &photo, "null:"])), Ok(true));
    assert_eq!(super::compare(&args(&[&photo, &blurred, "null:"])), Ok(false));
    assert!(super::compare(&args(&[&photo, &blurred, out])).is_err());
    let rmse: Vec<String> = ["-metric", "RMSE", &photo, &blurred].map(String::from).to_vec();
    assert!(super::compare(&rmse).unwrap_err().contains("SSIM"));
}
