use std::string::String;
use std::{eprintln, format};

use zune_core::bit_depth::BitDepth;

use super::*;

const WHITE: [u8; 4] = [255; 4];
const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const CLEAR: [u8; 4] = [0; 4];

fn try_draw(image: &mut Image, source: &str) -> Result<(), String> {
    Mvg::new(source).execute(image).map_err(|e| e.to_string())
}

/// Draw on a white 40x30 image
fn drawn(source: &str) -> Image {
    let mut image = Image::fill(255_u8, ColorSpace::RGBA, 40, 30);
    try_draw(&mut image, source).unwrap_or_else(|e| panic!("{source}: {e}"));
    image
}

fn pixel(image: &Image, x: usize, y: usize) -> [u8; 4] {
    let i = y * image.width() + x;
    [0, 1, 2, 3].map(|c| image.channels_ref(false)[c].as_bytes()[i])
}

fn error(source: &str) -> String {
    let mut image = Image::fill(255_u8, ColorSpace::RGBA, 40, 30);
    match try_draw(&mut image, source) {
        Ok(()) => panic!("`{source}` should be an error"),
        Err(e) => e,
    }
}

#[test]
fn contexts_are_saved_and_restored() {
    let image = drawn(
        "fill red push graphic-context fill blue translate 20,0 rectangle 0,0 5,5 \
         pop graphic-context rectangle 0,0 5,5",
    );
    assert_eq!((pixel(&image, 2, 2), pixel(&image, 22, 2)), (RED, BLUE));
}

#[test]
fn transformations_apply_to_what_comes_after() {
    // scaled, then moved by the scaled amount
    let image = drawn("scale 2,2 translate 5,5 fill red rectangle 0,0 2,2");
    assert_eq!((pixel(&image, 10, 10), pixel(&image, 14, 14)), (RED, RED));
    assert_eq!((pixel(&image, 9, 10), pixel(&image, 15, 14)), (WHITE, WHITE));
    // x' = sx x + ry y + tx, y' = rx x + sy y + ty
    let image = drawn("affine 1,1,0,1,3,2 fill red point 5,4");
    assert_eq!(pixel(&image, 8, 11), RED);
}

#[test]
fn definitions() {
    let image =
        drawn("push symbol s rectangle 0,0 3,3 pop symbol fill red use s translate 10,0 use s");
    assert_eq!((pixel(&image, 1, 1), pixel(&image, 5, 1), pixel(&image, 11, 1)), (RED, WHITE, RED));

    let image = drawn("push class \"c\" fill red pop class class c rectangle 0,0 3,3");
    assert_eq!(pixel(&image, 1, 1), RED);

    // what is in defs is not drawn, what comes after is
    let image =
        drawn("push defs fill red rectangle 0,0 3,3 pop defs fill blue rectangle 9,9 12,12");
    assert_eq!((pixel(&image, 1, 1), pixel(&image, 10, 10)), (WHITE, BLUE));
}

#[test]
fn clip_paths_and_masks() {
    let clip = "push clip-path c rectangle 0,0 9,29 pop clip-path push graphic-context \
                clip-path url(#c) fill red rectangle 0,0 39,29 pop graphic-context";
    let image = drawn(&clip.replace("url(#c)", "c"));
    assert_eq!((pixel(&image, 5, 5), pixel(&image, 15, 5)), (RED, WHITE));
    // a mask hides, and colors in a clip path don't matter
    let mask = "push mask m fill none rectangle 0,0 9,29 fill white rectangle 0,0 9,29 pop mask \
                mask m fill red color 0,0 reset";
    let image = drawn(mask);
    assert_eq!((pixel(&image, 5, 5), pixel(&image, 15, 5)), (WHITE, RED));
}

#[test]
fn patterns_and_gradients() {
    let image = drawn(
        "push pattern p 0,0 4,4 fill red rectangle 0,0 1,3 pop pattern fill p rectangle 0,0 39,29",
    );
    let row: Vec<bool> = (0..8).map(|x| pixel(&image, x, 9) == RED).collect();
    assert_eq!(row, [true, true, false, false, true, true, false, false]);

    let image = drawn("stop-color red 0 stop-color blue 100%");
    assert_eq!((pixel(&image, 9, 0), pixel(&image, 9, 29)), (RED, BLUE));
}

#[test]
fn paint_methods() {
    let two = "fill blue rectangle 0,0 4,4 rectangle 10,10 14,14 fill red ";
    let count = |method: &str| {
        let image = drawn(&format!("{two} color 2,2 {method}"));
        (0..30 * 40).filter(|i| pixel(&image, i % 40, i / 40) == RED).count()
    };
    assert_eq!(count("point"), 1);
    assert_eq!(count("floodfill"), 25);
    assert_eq!(count("replace"), 50);
    assert_eq!(count("reset"), 1200);
    // outside of the image there is nothing to change
    assert_eq!(pixel(&drawn("fill red color -5,99 floodfill"), 0, 0), WHITE);
}

#[test]
fn opacity() {
    let image = drawn("fill red fill-opacity 50% rectangle 0,0 5,5");
    assert_eq!(pixel(&image, 2, 2), [255, 127, 127, 255]);
    // `none` stays invisible
    assert_eq!(pixel(&drawn("fill none fill-opacity 0.5 rectangle 0,0 5,5"), 2, 2), WHITE);
    let image = drawn("compliance SVG opacity 0.5 opacity 0 fill red rectangle 0,0 5,5");
    assert_eq!(pixel(&image, 2, 2), WHITE);
}

#[test]
fn size_is_from_the_view_box() {
    for (source, size) in [
        ("viewbox 0 0 128 100", Some((128.0, 100.0))),
        ("viewbox 20,10,128,100 fill red", Some((108.0, 90.0))),
        ("# a comment\r\npush graphic-context\r\n\t viewbox 0 0 5.5 4\r\n", Some((5.5, 4.0))),
        // the first complete one
        ("viewbox 0 0 9\nviewbox 0 0 3 4\nviewbox 0 0 5 6", Some((3.0, 4.0))),
        // it has to start a line
        ("fill red viewbox 0 0 50 50", None),
        ("viewbox 5 5 0 9\nviewbox 0 0 3 4", None),
        ("viewbox 0 0 nan 9", None),
        ("'viewbox' 0 0 5 5", None),
        ("fill red", None),
        ("", None),
    ] {
        assert_eq!(Mvg::new(source).size(), size, "{source}");
    }
}

#[test]
fn renders_on_a_new_image() {
    let drawing = Mvg::new("viewbox 0 0 40 30\nfill red rectangle 10,10 19,19");
    let image = drawing.render(None, 1.0, [1.0; 4]).unwrap();
    assert_eq!((image.dimensions(), image.colorspace()), ((40, 30), ColorSpace::RGB));

    // everything is scaled, also with a size
    for size in [None, Some((40, 30))] {
        let image = drawing.render(size, 2.0, [0.0; 4]).unwrap();
        assert_eq!((image.dimensions(), image.colorspace()), ((80, 60), ColorSpace::RGBA));
        assert_eq!(pixel(&image, 30, 30), RED);
        assert_eq!((pixel(&image, 10, 10), pixel(&image, 45, 45)), ([0; 4], [0; 4]));
    }
    let odd = Mvg::new("viewbox 0 0 64.4 64.6");
    let size = |scale| odd.render(None, scale, [1.0; 4]).unwrap().dimensions();
    assert_eq!((size(1.0), size(1.5), size(0.1)), ((64, 65), (96, 97), (6, 6)));
    // a size wins over the view box
    assert_eq!(drawing.render(Some((7, 5)), 1.0, [1.0; 4]).unwrap().dimensions(), (7, 5));

    for (source, size, scale) in [
        ("fill red", None, 1.0),
        ("viewbox 0 0 1e9 1e9", None, 1.0),
        ("viewbox 0 0 100 100", None, 1e300),
        ("viewbox 0 0 100 100", None, f64::NAN),
        ("viewbox 0 0 100 100", None, -1.0),
        ("viewbox 0 0 100 100", None, 0.001),
        ("fill red", Some((0, 5)), 1.0),
        ("nonsense", Some((5, 5)), 1.0),
    ] {
        assert!(Mvg::new(source).render(size, scale, [1.0; 4]).is_err(), "{source} {scale}");
    }
}

#[test]
fn settings_are_the_start() {
    let mut settings = Settings::default();
    settings.set("fill", "red").unwrap();
    settings.set("stroke", "blue").unwrap();
    settings.set("stroke-width", "2").unwrap();
    // spaces need no quotes
    settings.set("font", "DejaVu Sans Bold").unwrap();
    assert_eq!(settings.text.find.name.as_deref(), Some("DejaVu Sans Bold"));
    settings.set("font", "none").unwrap();
    assert_eq!(settings.text.find.name, None);
    for (keyword, value) in
        [("stroke-width", "wide"), ("line", "0,0"), ("font-style", "x"), ("fill", "")]
    {
        assert!(settings.set(keyword, value).is_err(), "{keyword}");
    }
    let mut image = Image::fill(255_u8, ColorSpace::RGBA, 40, 30);
    Mvg::new("rectangle 5,5 15,15").with_settings(settings).execute(&mut image).unwrap();
    assert_eq!((pixel(&image, 10, 10), pixel(&image, 5, 10)), (RED, BLUE));
}

/// The image keeps its colorspace and depth, except where a gray image gets a color
#[test]
fn keeps_the_colorspace() {
    use ColorSpace::{Luma, LumaA, ARGB, BGR, BGRA, RGB, RGBA};
    for (from, gray, red) in [
        (Luma, Luma, RGB),
        (LumaA, LumaA, RGBA),
        (RGB, RGB, RGB),
        (BGR, BGR, BGR),
        (BGRA, BGRA, BGRA),
        (ARGB, ARGB, ARGB),
    ] {
        for depth in [BitDepth::Eight, BitDepth::Sixteen, BitDepth::Float32] {
            for (source, to) in [("fill gray50 line 0,0 9,9", gray), ("fill red line 0,0 9,9", red)]
            {
                let mut image = Image::fill(200_u8, from, 40, 30);
                image.convert_depth(depth).unwrap();
                let before =
                    image.channels_ref(false)[0].as_bytes()[600 * depth.size_of()..].to_vec();
                try_draw(&mut image, source).unwrap();
                assert_eq!((image.colorspace(), image.depth()), (to, depth), "{from:?} {source}");
                if to == from {
                    let after = &image.channels_ref(false)[0].as_bytes()[600 * depth.size_of()..];
                    assert_eq!(after, before, "{from:?} {depth:?}: pixels that were not drawn on");
                }
            }
        }
    }
    // alpha is added when something becomes transparent
    let mut image = Image::fill(200_u8, RGB, 9, 9);
    try_draw(&mut image, "fill none color 0,0 point").unwrap();
    assert_eq!((image.colorspace(), pixel(&image, 0, 0)), (RGBA, CLEAR));
}

#[test]
fn text_positions() {
    if TextStyle::default().find_font().is_err() {
        eprintln!("skipped: no font is installed");
        return;
    }
    let extent = |source: &str| {
        let mut image = Image::fill(255_u8, ColorSpace::RGBA, 200, 100);
        try_draw(&mut image, source).unwrap();
        let dark = |i: &usize| pixel(&image, i % 200, i / 200)[0] < 128;
        let on: Vec<usize> = (0..200 * 100).filter(dark).collect();
        assert!(!on.is_empty(), "{source}");
        let xs = on.iter().map(|i| i % 200);
        (xs.clone().min().unwrap(), xs.max().unwrap(), on[0] / 200, on[on.len() - 1] / 200)
    };
    let (left, right, top, bottom) = extent("font-size 20 text 50,50 'HH'");
    assert!((50..=53).contains(&left) && right > left + 15, "{left} {right}");
    assert!(top < 40 && (48..=50).contains(&bottom), "{top} {bottom}");

    let (left, right, ..) = extent("font-size 20 text-align center text 100,50 'HH'");
    assert!((left + right).abs_diff(200) <= 3, "{left} {right}");
    let (.., right, _, bottom) = extent("font-size 20 gravity southeast text 10,0 'HH'");
    assert!((185..=190).contains(&right) && bottom > 90, "{right} {bottom}");
    // two lines, and an underline
    let (_, _, top, bottom) = extent(r"font-size 20 text 50,50 'H\nH'");
    assert!(bottom - top > 30);
    let (.., bottom) = extent("font-size 20 decorate underline text 50,50 'HH'");
    assert!(bottom > 50);
}

#[test]
fn escapes_in_text() {
    assert_eq!(expand_escapes(r"a\nb %wx%h 5%% \\n %z", (30, 20)), "a\nb 30x20 5% \\n %z");
}

#[test]
fn errors_say_what_is_wrong() {
    for (source, message) in [
        ("cube 0,0", "cube"),
        ("line 0,0", "1 points"),
        ("fill nocolor", "nocolor"),
        ("rotate x", "expected a number"),
        ("stroke-dasharray 5 0", "dashes"),
        ("push graphic-context", "without `pop`"),
        ("pop graphic-context", "without `push`"),
        ("pop defs", "without `push`"),
        ("push pattern p 0,0 5,5", "without a matching"),
        ("push pattern p 0,0 0,5 pop pattern", "pattern size"),
        ("push pattern p 0,0 1e9,1e9 pop pattern", "pattern size"),
        ("use nothing", "not defined"),
        ("image over 0,0 0,0 x.png", "can't load images"),
        ("path 'M 0'", "path"),
        ("'text'", "expected a drawing primitive"),
        ("text 0,0", "missing text"),
        ("ellipse 5,5 9,9 0,1e12", "too large"),
        ("font nosuchfont text 0,0 'a'", "nosuchfont"),
        ("direction right-to-left", "right-to-left"),
    ] {
        let e = error(source);
        assert!(e.contains(message), "`{source}`: {e}");
    }
}

/// Definitions that use themselves, or each other many times, stop
#[test]
fn endless_definitions_are_errors() {
    assert!(error("push symbol a use a pop symbol use a").contains("nested"));
    assert!(error("push pattern p 0,0 4,4 fill p point 0,0 pop pattern fill p").contains("nested"));
    assert!(error("push class c class c pop class class c").contains("nested"));
    let mut source = "push symbol a0 point 0,0 pop symbol ".to_string();
    for i in 1..30 {
        source += &format!("push symbol a{i} use a{0} use a{0} pop symbol ", i - 1);
    }
    assert!(error(&(source + "use a29")).contains("nested"));
}

#[test]
fn far_away_and_empty_shapes_are_fine() {
    for source in [
        "",
        " ; # only a comment",
        "rectangle 1e30,1e30 -1e30,-1e30",
        "line -1e9,5 1e9,6",
        "stroke red stroke-width 1e9 line 0,0 5,5",
        "stroke red stroke-dasharray 0.0001 line 0,0 1e6,1e6",
        "stroke red line 5,5 5,5",
        "ellipse 5,5 0,0 0,360",
        "ellipse 5,5 9,9 -36000,36000",
        "roundrectangle 5,5 5,5 9,9",
        "scale 0,0 rectangle 0,0 5,5",
        "scale 1e30,1e30 circle 1,1 2,2",
        "path ''",
        "polyline 1,1",
    ] {
        drawn(source);
    }
}
