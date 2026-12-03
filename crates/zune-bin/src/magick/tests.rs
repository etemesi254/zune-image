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

    let mut failures = vec![];
    for (args, tolerance) in CASES {
        let mut im_args: Vec<&str> = args.to_vec();
        im_args.push("expected.png");
        run_im(&im, &dir, &im_args);

        let out = dir.join("actual.png");
        let zune_args: Vec<String> = args
            .iter()
            .map(|a| {
                let p = dir.join(a);
                if p.exists() {
                    p.to_string_lossy().into_owned()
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
fn reports_unsupported_options() {
    let args: Vec<String> = ["in.png", "-distort", "SRT", "30", "out.png"]
        .map(String::from)
        .to_vec();
    let err = super::run(&args).unwrap_err();
    assert!(err.contains("-distort"), "{err}");
}
