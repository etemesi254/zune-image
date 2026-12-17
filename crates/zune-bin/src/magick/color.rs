/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! ImageMagick color arguments, e.g. for `-background` and `-bordercolor`.

/// A normalized RGBA color
pub type Rgba = [f32; 4];

const NAMED: &[(&str, [u8; 3])] = &[
    ("black", [0, 0, 0]),
    ("white", [255, 255, 255]),
    ("red", [255, 0, 0]),
    ("green", [0, 128, 0]),
    ("lime", [0, 255, 0]),
    ("blue", [0, 0, 255]),
    ("yellow", [255, 255, 0]),
    ("cyan", [0, 255, 255]),
    ("aqua", [0, 255, 255]),
    ("magenta", [255, 0, 255]),
    ("fuchsia", [255, 0, 255]),
    ("gray", [128, 128, 128]),
    ("grey", [128, 128, 128]),
    ("silver", [192, 192, 192]),
    ("maroon", [128, 0, 0]),
    ("navy", [0, 0, 128]),
    ("olive", [128, 128, 0]),
    ("purple", [128, 0, 128]),
    ("teal", [0, 128, 128]),
    ("orange", [255, 165, 0]),
    ("pink", [255, 192, 203]),
    ("brown", [165, 42, 42]),
];

/// Parse an ImageMagick color: a name, `none`/`transparent`, `#rgb`, `#rgba`,
/// `#rrggbb`, `#rrggbbaa`, `#rrrrggggbbbb`, `rgb(r,g,b)`, `rgba(r,g,b,a)`,
/// `gray(v)` or `grayN` (N percent, e.g. `gray50`).
pub fn parse_color(spec: &str) -> Result<Rgba, String> {
    let s = spec.trim().to_lowercase();
    let err = || format!("unrecognized color `{spec}`");

    if s == "none" || s == "transparent" {
        return Ok([0.0, 0.0, 0.0, 0.0]);
    }
    if let Some((_, rgb)) = NAMED.iter().find(|(name, _)| *name == s) {
        return Ok([
            f32::from(rgb[0]) / 255.0,
            f32::from(rgb[1]) / 255.0,
            f32::from(rgb[2]) / 255.0,
            1.0,
        ]);
    }
    // gray50 / grey50: N percent gray
    for prefix in ["gray", "grey"] {
        if let Some(n) = s.strip_prefix(prefix) {
            if let Ok(v) = n.parse::<f32>() {
                let v = (v / 100.0).clamp(0.0, 1.0);
                return Ok([v, v, v, 1.0]);
            }
        }
    }
    if let Some(hex) = s.strip_prefix('#') {
        return parse_hex(hex).ok_or_else(err);
    }
    if let Some((func, rest)) = s.split_once('(') {
        let args = rest.strip_suffix(')').ok_or_else(err)?;
        let values: Vec<&str> = args.split(',').map(str::trim).collect();
        // color components: 0-255 or a percentage. alpha: 0-1 or a percentage
        let component = |v: &str| -> Result<f32, String> {
            match v.strip_suffix('%') {
                Some(p) => p.parse::<f32>().map(|x| x / 100.0).map_err(|_| err()),
                None => v.parse::<f32>().map(|x| x / 255.0).map_err(|_| err()),
            }
        };
        let alpha = |v: &str| -> Result<f32, String> {
            match v.strip_suffix('%') {
                Some(p) => p.parse::<f32>().map(|x| x / 100.0).map_err(|_| err()),
                None => v.parse::<f32>().map_err(|_| err()),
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
            _ => return Err(err()),
        };
        return Ok(c.map(|x| x.clamp(0.0, 1.0)));
    }
    Err(err())
}

fn parse_hex(hex: &str) -> Option<Rgba> {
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
        assert_eq!(
            parse_color("rgba(0,0,255,0.5)").unwrap(),
            [0.0, 0.0, 1.0, 0.5]
        );
        assert_eq!(parse_color("gray50").unwrap(), [0.5, 0.5, 0.5, 1.0]);
        assert_eq!(parse_color("gray(50%)").unwrap(), [0.5, 0.5, 0.5, 1.0]);
        assert!((parse_color("#DFDFDF").unwrap()[0] - 0.8745).abs() < 1e-3);
        assert!(parse_color("notacolor").is_err());
        assert!(parse_color("#12345").is_err());
    }
}
