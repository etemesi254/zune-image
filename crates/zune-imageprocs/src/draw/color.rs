/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Colors as text: names, hex codes, `rgb()`, `hsl()` and `gray()`.

use zune_image::errors::ImageErrors;

use crate::prelude::*;

/// Red, green, blue and alpha from 0 to 1, not premultiplied
pub type Rgba = [f32; 4];

/// ImageMagick's color names (SVG and X11) as 0xRRGGBB, sorted by name. `gray0` to
/// `gray100` are computed.
#[rustfmt::skip]
#[allow(clippy::unreadable_literal)]
const NAMED: &[(&str, u32)] = &[
    ("aliceblue", 0xf0f8ff), ("antiquewhite", 0xfaebd7), ("antiquewhite1", 0xffefdb),
    ("antiquewhite2", 0xeedfcc), ("antiquewhite3", 0xcdc0b0), ("antiquewhite4", 0x8b8378),
    ("aqua", 0x00ffff), ("aquamarine", 0x7fffd4), ("aquamarine1", 0x7fffd4),
    ("aquamarine2", 0x76eec6), ("aquamarine3", 0x66cdaa), ("aquamarine4", 0x458b74),
    ("azure", 0xf0ffff), ("azure1", 0xf0ffff), ("azure2", 0xe0eeee), ("azure3", 0xc1cdcd),
    ("azure4", 0x838b8b), ("beige", 0xf5f5dc), ("bisque", 0xffe4c4), ("bisque1", 0xffe4c4),
    ("bisque2", 0xeed5b7), ("bisque3", 0xcdb79e), ("bisque4", 0x8b7d6b), ("black", 0x000000),
    ("blanchedalmond", 0xffebcd), ("blue", 0x0000ff), ("blue1", 0x0000ff), ("blue2", 0x0000ee),
    ("blue3", 0x0000cd), ("blue4", 0x00008b), ("blueviolet", 0x8a2be2), ("brown", 0xa52a2a),
    ("brown1", 0xff4040), ("brown2", 0xee3b3b), ("brown3", 0xcd3333), ("brown4", 0x8b2323),
    ("burlywood", 0xdeb887), ("burlywood1", 0xffd39b), ("burlywood2", 0xeec591),
    ("burlywood3", 0xcdaa7d), ("burlywood4", 0x8b7355), ("cadetblue", 0x5f9ea0),
    ("cadetblue1", 0x98f5ff), ("cadetblue2", 0x8ee5ee), ("cadetblue3", 0x7ac5cd),
    ("cadetblue4", 0x53868b), ("chartreuse", 0x7fff00), ("chartreuse1", 0x7fff00),
    ("chartreuse2", 0x76ee00), ("chartreuse3", 0x66cd00), ("chartreuse4", 0x458b00),
    ("chocolate", 0xd2691e), ("chocolate1", 0xff7f24), ("chocolate2", 0xee7621),
    ("chocolate3", 0xcd661d), ("chocolate4", 0x8b4513), ("coral", 0xff7f50), ("coral1", 0xff7256),
    ("coral2", 0xee6a50), ("coral3", 0xcd5b45), ("coral4", 0x8b3e2f),
    ("cornflowerblue", 0x6495ed), ("cornsilk", 0xfff8dc), ("cornsilk1", 0xfff8dc),
    ("cornsilk2", 0xeee8cd), ("cornsilk3", 0xcdc8b1), ("cornsilk4", 0x8b8878),
    ("crimson", 0xdc143c), ("cyan", 0x00ffff), ("cyan1", 0x00ffff), ("cyan2", 0x00eeee),
    ("cyan3", 0x00cdcd), ("cyan4", 0x008b8b), ("darkblue", 0x00008b), ("darkcyan", 0x008b8b),
    ("darkgoldenrod", 0xb8860b), ("darkgoldenrod1", 0xffb90f), ("darkgoldenrod2", 0xeead0e),
    ("darkgoldenrod3", 0xcd950c), ("darkgoldenrod4", 0x8b6508), ("darkgray", 0xa9a9a9),
    ("darkgreen", 0x006400), ("darkgrey", 0xa9a9a9), ("darkkhaki", 0xbdb76b),
    ("darkmagenta", 0x8b008b), ("darkolivegreen", 0x556b2f), ("darkolivegreen1", 0xcaff70),
    ("darkolivegreen2", 0xbcee68), ("darkolivegreen3", 0xa2cd5a), ("darkolivegreen4", 0x6e8b3d),
    ("darkorange", 0xff8c00), ("darkorange1", 0xff7f00), ("darkorange2", 0xee7600),
    ("darkorange3", 0xcd6600), ("darkorange4", 0x8b4500), ("darkorchid", 0x9932cc),
    ("darkorchid1", 0xbf3eff), ("darkorchid2", 0xb23aee), ("darkorchid3", 0x9a32cd),
    ("darkorchid4", 0x68228b), ("darkred", 0x8b0000), ("darksalmon", 0xe9967a),
    ("darkseagreen", 0x8fbc8f), ("darkseagreen1", 0xc1ffc1), ("darkseagreen2", 0xb4eeb4),
    ("darkseagreen3", 0x9bcd9b), ("darkseagreen4", 0x698b69), ("darkslateblue", 0x483d8b),
    ("darkslategray", 0x2f4f4f), ("darkslategray1", 0x97ffff), ("darkslategray2", 0x8deeee),
    ("darkslategray3", 0x79cdcd), ("darkslategray4", 0x528b8b), ("darkslategrey", 0x2f4f4f),
    ("darkturquoise", 0x00ced1), ("darkviolet", 0x9400d3), ("deeppink", 0xff1493),
    ("deeppink1", 0xff1493), ("deeppink2", 0xee1289), ("deeppink3", 0xcd1076),
    ("deeppink4", 0x8b0a50), ("deepskyblue", 0x00bfff), ("deepskyblue1", 0x00bfff),
    ("deepskyblue2", 0x00b2ee), ("deepskyblue3", 0x009acd), ("deepskyblue4", 0x00688b),
    ("dimgray", 0x696969), ("dimgrey", 0x696969), ("dodgerblue", 0x1e90ff),
    ("dodgerblue1", 0x1e90ff), ("dodgerblue2", 0x1c86ee), ("dodgerblue3", 0x1874cd),
    ("dodgerblue4", 0x104e8b), ("firebrick", 0xb22222), ("firebrick1", 0xff3030),
    ("firebrick2", 0xee2c2c), ("firebrick3", 0xcd2626), ("firebrick4", 0x8b1a1a),
    ("floralwhite", 0xfffaf0), ("forestgreen", 0x228b22), ("fractal", 0x808080),
    ("fuchsia", 0xff00ff), ("gainsboro", 0xdcdcdc), ("ghostwhite", 0xf8f8ff), ("gold", 0xffd700),
    ("gold1", 0xffd700), ("gold2", 0xeec900), ("gold3", 0xcdad00), ("gold4", 0x8b7500),
    ("goldenrod", 0xdaa520), ("goldenrod1", 0xffc125), ("goldenrod2", 0xeeb422),
    ("goldenrod3", 0xcd9b1d), ("goldenrod4", 0x8b6914), ("gray", 0x808080), ("green", 0x008000),
    ("green1", 0x00ff00), ("green2", 0x00ee00), ("green3", 0x00cd00), ("green4", 0x008b00),
    ("greenyellow", 0xadff2f), ("grey", 0x808080), ("honeydew", 0xf0fff0),
    ("honeydew1", 0xf0fff0), ("honeydew2", 0xe0eee0), ("honeydew3", 0xc1cdc1),
    ("honeydew4", 0x838b83), ("hotpink", 0xff69b4), ("hotpink1", 0xff6eb4),
    ("hotpink2", 0xee6aa7), ("hotpink3", 0xcd6090), ("hotpink4", 0x8b3a62),
    ("indianred", 0xcd5c5c), ("indianred1", 0xff6a6a), ("indianred2", 0xee6363),
    ("indianred3", 0xcd5555), ("indianred4", 0x8b3a3a), ("indigo", 0x4b0082), ("ivory", 0xfffff0),
    ("ivory1", 0xfffff0), ("ivory2", 0xeeeee0), ("ivory3", 0xcdcdc1), ("ivory4", 0x8b8b83),
    ("khaki", 0xf0e68c), ("khaki1", 0xfff68f), ("khaki2", 0xeee685), ("khaki3", 0xcdc673),
    ("khaki4", 0x8b864e), ("lavender", 0xe6e6fa), ("lavenderblush", 0xfff0f5),
    ("lavenderblush1", 0xfff0f5), ("lavenderblush2", 0xeee0e5), ("lavenderblush3", 0xcdc1c5),
    ("lavenderblush4", 0x8b8386), ("lawngreen", 0x7cfc00), ("lemonchiffon", 0xfffacd),
    ("lemonchiffon1", 0xfffacd), ("lemonchiffon2", 0xeee9bf), ("lemonchiffon3", 0xcdc9a5),
    ("lemonchiffon4", 0x8b8970), ("lightblue", 0xadd8e6), ("lightblue1", 0xbfefff),
    ("lightblue2", 0xb2dfee), ("lightblue3", 0x9ac0cd), ("lightblue4", 0x68838b),
    ("lightcoral", 0xf08080), ("lightcyan", 0xe0ffff), ("lightcyan1", 0xe0ffff),
    ("lightcyan2", 0xd1eeee), ("lightcyan3", 0xb4cdcd), ("lightcyan4", 0x7a8b8b),
    ("lightgoldenrod", 0xeedd82), ("lightgoldenrod1", 0xffec8b), ("lightgoldenrod2", 0xeedc82),
    ("lightgoldenrod3", 0xcdbe70), ("lightgoldenrod4", 0x8b814c),
    ("lightgoldenrodyellow", 0xfafad2), ("lightgray", 0xd3d3d3), ("lightgreen", 0x90ee90),
    ("lightgrey", 0xd3d3d3), ("lightpink", 0xffb6c1), ("lightpink1", 0xffaeb9),
    ("lightpink2", 0xeea2ad), ("lightpink3", 0xcd8c95), ("lightpink4", 0x8b5f65),
    ("lightsalmon", 0xffa07a), ("lightsalmon1", 0xffa07a), ("lightsalmon2", 0xee9572),
    ("lightsalmon3", 0xcd8162), ("lightsalmon4", 0x8b5742), ("lightseagreen", 0x20b2aa),
    ("lightskyblue", 0x87cefa), ("lightskyblue1", 0xb0e2ff), ("lightskyblue2", 0xa4d3ee),
    ("lightskyblue3", 0x8db6cd), ("lightskyblue4", 0x607b8b), ("lightslateblue", 0x8470ff),
    ("lightslategray", 0x778899), ("lightslategrey", 0x778899), ("lightsteelblue", 0xb0c4de),
    ("lightsteelblue1", 0xcae1ff), ("lightsteelblue2", 0xbcd2ee), ("lightsteelblue3", 0xa2b5cd),
    ("lightsteelblue4", 0x6e7b8b), ("lightyellow", 0xffffe0), ("lightyellow1", 0xffffe0),
    ("lightyellow2", 0xeeeed1), ("lightyellow3", 0xcdcdb4), ("lightyellow4", 0x8b8b7a),
    ("lime", 0x00ff00), ("limegreen", 0x32cd32), ("linen", 0xfaf0e6), ("magenta", 0xff00ff),
    ("magenta1", 0xff00ff), ("magenta2", 0xee00ee), ("magenta3", 0xcd00cd),
    ("magenta4", 0x8b008b), ("maroon", 0x800000), ("maroon1", 0xff34b3), ("maroon2", 0xee30a7),
    ("maroon3", 0xcd2990), ("maroon4", 0x8b1c62), ("mediumaquamarine", 0x66cdaa),
    ("mediumblue", 0x0000cd), ("mediumforestgreen", 0x32814b), ("mediumgoldenrod", 0xd1c166),
    ("mediumorchid", 0xba55d3), ("mediumorchid1", 0xe066ff), ("mediumorchid2", 0xd15fee),
    ("mediumorchid3", 0xb452cd), ("mediumorchid4", 0x7a378b), ("mediumpurple", 0x9370db),
    ("mediumpurple1", 0xab82ff), ("mediumpurple2", 0x9f79ee), ("mediumpurple3", 0x8968cd),
    ("mediumpurple4", 0x5d478b), ("mediumseagreen", 0x3cb371), ("mediumslateblue", 0x7b68ee),
    ("mediumspringgreen", 0x00fa9a), ("mediumturquoise", 0x48d1cc), ("mediumvioletred", 0xc71585),
    ("midnightblue", 0x191970), ("mintcream", 0xf5fffa), ("mistyrose", 0xffe4e1),
    ("mistyrose1", 0xffe4e1), ("mistyrose2", 0xeed5d2), ("mistyrose3", 0xcdb7b5),
    ("mistyrose4", 0x8b7d7b), ("moccasin", 0xffe4b5), ("navajowhite", 0xffdead),
    ("navajowhite1", 0xffdead), ("navajowhite2", 0xeecfa1), ("navajowhite3", 0xcdb38b),
    ("navajowhite4", 0x8b795e), ("navy", 0x000080), ("navyblue", 0x000080), ("oldlace", 0xfdf5e6),
    ("olive", 0x808000), ("olivedrab", 0x6b8e23), ("olivedrab1", 0xc0ff3e),
    ("olivedrab2", 0xb3ee3a), ("olivedrab3", 0x9acd32), ("olivedrab4", 0x698b22),
    ("orange", 0xffa500), ("orange1", 0xffa500), ("orange2", 0xee9a00), ("orange3", 0xcd8500),
    ("orange4", 0x8b5a00), ("orangered", 0xff4500), ("orangered1", 0xff4500),
    ("orangered2", 0xee4000), ("orangered3", 0xcd3700), ("orangered4", 0x8b2500),
    ("orchid", 0xda70d6), ("orchid1", 0xff83fa), ("orchid2", 0xee7ae9), ("orchid3", 0xcd69c9),
    ("orchid4", 0x8b4789), ("palegoldenrod", 0xeee8aa), ("palegreen", 0x98fb98),
    ("palegreen1", 0x9aff9a), ("palegreen2", 0x90ee90), ("palegreen3", 0x7ccd7c),
    ("palegreen4", 0x548b54), ("paleturquoise", 0xafeeee), ("paleturquoise1", 0xbbffff),
    ("paleturquoise2", 0xaeeeee), ("paleturquoise3", 0x96cdcd), ("paleturquoise4", 0x668b8b),
    ("palevioletred", 0xdb7093), ("palevioletred1", 0xff82ab), ("palevioletred2", 0xee799f),
    ("palevioletred3", 0xcd6889), ("palevioletred4", 0x8b475d), ("papayawhip", 0xffefd5),
    ("peachpuff", 0xffdab9), ("peachpuff1", 0xffdab9), ("peachpuff2", 0xeecbad),
    ("peachpuff3", 0xcdaf95), ("peachpuff4", 0x8b7765), ("peru", 0xcd853f), ("pink", 0xffc0cb),
    ("pink1", 0xffb5c5), ("pink2", 0xeea9b8), ("pink3", 0xcd919e), ("pink4", 0x8b636c),
    ("plum", 0xdda0dd), ("plum1", 0xffbbff), ("plum2", 0xeeaeee), ("plum3", 0xcd96cd),
    ("plum4", 0x8b668b), ("powderblue", 0xb0e0e6), ("purple", 0x800080), ("purple1", 0x9b30ff),
    ("purple2", 0x912cee), ("purple3", 0x7d26cd), ("purple4", 0x551a8b), ("red", 0xff0000),
    ("red1", 0xff0000), ("red2", 0xee0000), ("red3", 0xcd0000), ("red4", 0x8b0000),
    ("rosybrown", 0xbc8f8f), ("rosybrown1", 0xffc1c1), ("rosybrown2", 0xeeb4b4),
    ("rosybrown3", 0xcd9b9b), ("rosybrown4", 0x8b6969), ("royalblue", 0x4169e1),
    ("royalblue1", 0x4876ff), ("royalblue2", 0x436eee), ("royalblue3", 0x3a5fcd),
    ("royalblue4", 0x27408b), ("saddlebrown", 0x8b4513), ("salmon", 0xfa8072),
    ("salmon1", 0xff8c69), ("salmon2", 0xee8262), ("salmon3", 0xcd7054), ("salmon4", 0x8b4c39),
    ("sandybrown", 0xf4a460), ("seagreen", 0x2e8b57), ("seagreen1", 0x54ff9f),
    ("seagreen2", 0x4eee94), ("seagreen3", 0x43cd80), ("seagreen4", 0x2e8b57),
    ("seashell", 0xfff5ee), ("seashell1", 0xfff5ee), ("seashell2", 0xeee5de),
    ("seashell3", 0xcdc5bf), ("seashell4", 0x8b8682), ("sienna", 0xa0522d), ("sienna1", 0xff8247),
    ("sienna2", 0xee7942), ("sienna3", 0xcd6839), ("sienna4", 0x8b4726), ("silver", 0xc0c0c0),
    ("skyblue", 0x87ceeb), ("skyblue1", 0x87ceff), ("skyblue2", 0x7ec0ee), ("skyblue3", 0x6ca6cd),
    ("skyblue4", 0x4a708b), ("slateblue", 0x6a5acd), ("slateblue1", 0x836fff),
    ("slateblue2", 0x7a67ee), ("slateblue3", 0x6959cd), ("slateblue4", 0x473c8b),
    ("slategray", 0x708090), ("slategray1", 0xc6e2ff), ("slategray2", 0xb9d3ee),
    ("slategray3", 0x9fb6cd), ("slategray4", 0x6c7b8b), ("slategrey", 0x708090),
    ("snow", 0xfffafa), ("snow1", 0xfffafa), ("snow2", 0xeee9e9), ("snow3", 0xcdc9c9),
    ("snow4", 0x8b8989), ("springgreen", 0x00ff7f), ("springgreen1", 0x00ff7f),
    ("springgreen2", 0x00ee76), ("springgreen3", 0x00cd66), ("springgreen4", 0x008b45),
    ("steelblue", 0x4682b4), ("steelblue1", 0x63b8ff), ("steelblue2", 0x5cacee),
    ("steelblue3", 0x4f94cd), ("steelblue4", 0x36648b), ("tan", 0xd2b48c), ("tan1", 0xffa54f),
    ("tan2", 0xee9a49), ("tan3", 0xcd853f), ("tan4", 0x8b5a2b), ("teal", 0x008080),
    ("thistle", 0xd8bfd8), ("thistle1", 0xffe1ff), ("thistle2", 0xeed2ee), ("thistle3", 0xcdb5cd),
    ("thistle4", 0x8b7b8b), ("tomato", 0xff6347), ("tomato1", 0xff6347), ("tomato2", 0xee5c42),
    ("tomato3", 0xcd4f39), ("tomato4", 0x8b3626), ("turquoise", 0x40e0d0),
    ("turquoise1", 0x00f5ff), ("turquoise2", 0x00e5ee), ("turquoise3", 0x00c5cd),
    ("turquoise4", 0x00868b), ("violet", 0xee82ee), ("violetred", 0xd02090),
    ("violetred1", 0xff3e96), ("violetred2", 0xee3a8c), ("violetred3", 0xcd3278),
    ("violetred4", 0x8b2252), ("wheat", 0xf5deb3), ("wheat1", 0xffe7ba), ("wheat2", 0xeed8ae),
    ("wheat3", 0xcdba96), ("wheat4", 0x8b7e66), ("white", 0xffffff), ("whitesmoke", 0xf5f5f5),
    ("yellow", 0xffff00), ("yellow1", 0xffff00), ("yellow2", 0xeeee00), ("yellow3", 0xcdcd00),
    ("yellow4", 0x8b8b00), ("yellowgreen", 0x9acd32),
];

/// Parse a color as ImageMagick does: a name (SVG and X11), `none`/`transparent`, `#rgb`,
/// `#rgba`, `#rrggbb`, `#rrggbbaa`, `#rrrrggggbbbb`, `rgb(r,g,b)`, `rgba(r,g,b,a)`,
/// `hsl(h,s%,l%)`, `hsla(h,s%,l%,a)`, `gray(v)` or `grayN` (N percent, e.g. `gray50`).
///
/// # Errors
/// If it is none of these
///
/// # Example
/// ```
/// use zune_imageprocs::draw::color::parse_color;
///
/// assert_eq!(parse_color("#ff000080").unwrap(), [1.0, 0.0, 0.0, 128.0 / 255.0]);
/// assert_eq!(parse_color("CornflowerBlue").unwrap(), parse_color("rgb(100,149,237)").unwrap());
/// assert!(parse_color("no color").is_err());
/// ```
pub fn parse_color(spec: &str) -> Result<Rgba, ImageErrors> {
    parse(spec).ok_or_else(|| ImageErrors::GenericString(format!("unrecognized color `{spec}`")))
}

fn parse(spec: &str) -> Option<Rgba> {
    let s = spec.trim().to_lowercase();

    if s == "none" || s == "transparent" {
        return Some([0.0, 0.0, 0.0, 0.0]);
    }
    if let Ok(i) = NAMED.binary_search_by_key(&s.as_str(), |(name, _)| *name) {
        let [_, r, g, b] = NAMED[i].1.to_be_bytes().map(|v| f32::from(v) / 255.0);
        return Some([r, g, b, 1.0]);
    }
    // gray50 / grey50: N percent gray
    for prefix in ["gray", "grey"] {
        if let Some(n) = s.strip_prefix(prefix) {
            if let Ok(v) = n.parse::<f32>() {
                let v = (v / 100.0).clamp(0.0, 1.0);
                return Some([v, v, v, 1.0]);
            }
        }
    }
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex(hex);
    }
    if let Some((func, rest)) = s.split_once('(') {
        let args = rest.strip_suffix(')')?;
        let values: Vec<&str> = args.split(',').map(str::trim).collect();
        // color components: 0-255 or a percentage. alpha: 0-1 or a percentage
        let component = |v: &str| -> Option<f32> {
            match v.strip_suffix('%') {
                Some(p) => p.parse::<f32>().map(|x| x / 100.0).ok(),
                None => v.parse::<f32>().map(|x| x / 255.0).ok(),
            }
        };
        let alpha = |v: &str| -> Option<f32> {
            match v.strip_suffix('%') {
                Some(p) => p.parse::<f32>().map(|x| x / 100.0).ok(),
                None => v.parse::<f32>().ok(),
            }
        };
        let degrees = |v: &str| -> Option<f32> {
            match v.strip_suffix('%') {
                Some(p) => p.parse::<f32>().map(|x| x * 3.6).ok(),
                None => v.trim_end_matches("deg").parse::<f32>().ok(),
            }
        };
        let c = match (func, values.as_slice()) {
            ("rgb" | "srgb", [r, g, b]) => [component(r)?, component(g)?, component(b)?, 1.0],
            ("rgba" | "srgba", [r, g, b, a]) => {
                [component(r)?, component(g)?, component(b)?, alpha(a)?]
            }
            ("gray" | "grey", [v]) => {
                let v = component(v)?;
                [v, v, v, 1.0]
            }
            ("graya" | "greya", [v, a]) => {
                let v = component(v)?;
                [v, v, v, alpha(a)?]
            }
            ("hsl", [h, s, l]) => hsl(degrees(h)?, component(s)?, component(l)?, 1.0),
            ("hsla", [h, s, l, a]) => hsl(degrees(h)?, component(s)?, component(l)?, alpha(a)?),
            _ => return None,
        };
        return Some(c.map(|x| x.clamp(0.0, 1.0)));
    }
    None
}

fn hsl(hue: f32, saturation: f32, lightness: f32, alpha: f32) -> Rgba {
    let a = saturation * lightness.min(1.0 - lightness);
    let channel = |n: f32| {
        let k = (n + hue / 30.0) % 12.0;
        let k = if k < 0.0 { k + 12.0 } else { k };
        lightness - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)
    };
    [channel(0.0), channel(8.0), channel(4.0), alpha]
}

fn parse_hex(hex: &str) -> Option<Rgba> {
    if !hex.is_ascii() {
        return None;
    }
    let digits = |s: &str| u32::from_str_radix(s, 16).ok();
    let (n, per) = match hex.len() {
        3 | 4 => (hex.len(), 1),
        6 | 8 => (hex.len() / 2, 2),
        12 | 16 => (hex.len() / 4, 4),
        _ => return None,
    };
    let max = ((1u64 << (4 * per)) - 1) as f32;
    let mut out = [0.0, 0.0, 0.0, 1.0];
    for (i, slot) in out.iter_mut().take(n).enumerate() {
        let v = digits(&hex[i * per..(i + 1) * per])? as f32;
        *slot = v / max;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(parse_color("white").unwrap(), [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(parse_color("none").unwrap(), [0.0; 4]);
        assert_eq!(parse_color("#f00").unwrap(), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(parse_color("#00ff0080").unwrap()[3], 128.0 / 255.0);
        assert_eq!(parse_color("rgb(255,0,0)").unwrap(), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(parse_color("rgba(0,0,255,0.5)").unwrap(), [0.0, 0.0, 1.0, 0.5]);
        assert_eq!(parse_color("gray50").unwrap(), [0.5, 0.5, 0.5, 1.0]);
        assert_eq!(parse_color("gray(50%)").unwrap(), [0.5, 0.5, 0.5, 1.0]);
        assert!((parse_color("#DFDFDF").unwrap()[0] - 0.8745).abs() < 1e-3);
        assert_eq!(parse_color("CornflowerBlue").unwrap(), parse_color("#6495ed").unwrap());
        assert_eq!(parse_color("hsl(120,100%,25%)").unwrap(), [0.0, 0.5, 0.0, 1.0]);
        assert!(NAMED.is_sorted_by_key(|(name, _)| *name));
        assert!(parse_color("notacolor").is_err());
        assert!(parse_color("#12345").is_err());
        assert!(parse_color("#é1").is_err());
    }
}
