/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Parsers for compact command line values.
//!
//! Some operations take many numbers (a color matrix has 20, a 7x7 convolution 49)
//! or a mix of values and options. Rather than having one command line argument
//! per number, these take a single string, with presets for common cases and
//! `@file` for anything large.

use zune_imageprocs::color_matrix::ColorMatrix;
use zune_imageprocs::composite::Gravity;
use zune_imageprocs::convolve::Convolve;
use zune_imageprocs::pad::{Pad, PadMethod};
use zune_imageprocs::transfer_curve::TransferFunction;

/// Read the value from a file if it starts with `@`, otherwise return it as is.
///
/// In files, anything after a `#` on a line is ignored.
fn read_spec(spec: &str) -> Result<String, String> {
    match spec.strip_prefix('@') {
        Some(path) => {
            let contents = std::fs::read_to_string(path)
                .map_err(|e| format!("Could not read {path:?}: {e}"))?;
            Ok(contents
                .lines()
                .map(|line| line.split('#').next().unwrap_or(""))
                .collect::<Vec<_>>()
                .join("\n"))
        }
        None => Ok(spec.to_string()),
    }
}

/// Parse a list of numbers separated by commas, semicolons, or whitespace.
///
/// Semicolons and newlines are allowed so matrices can be written row by row,
/// e.g. `1,0,0;0,1,0;0,0,1`, but they carry no meaning.
pub fn parse_number_list(spec: &str) -> Result<Vec<f32>, String> {
    spec.split(|c: char| c == ',' || c == ';' || c.is_whitespace())
        .filter(|x| !x.is_empty())
        .map(|x| {
            x.parse::<f32>()
                .map_err(|_| format!("Could not parse {x:?} as a number"))
        })
        .collect()
}

/// Split `name:value` into the name and an optional value
fn split_option(spec: &str) -> (&str, Option<&str>) {
    match spec.split_once(':') {
        Some((a, b)) => (a.trim(), Some(b.trim())),
        None => (spec.trim(), None),
    }
}

fn parse_f32(value: &str, what: &str) -> Result<f32, String> {
    value
        .trim()
        .parse::<f32>()
        .map_err(|_| format!("Could not parse {what} {value:?} as a number"))
}

fn parse_usize(value: &str, what: &str) -> Result<usize, String> {
    value
        .trim()
        .parse::<usize>()
        .map_err(|_| format!("Could not parse {what} {value:?} as a whole number"))
}

pub const COLOR_MATRIX_PRESETS: &str =
    "identity, invert, grayscale[:amount], sepia[:amount], saturate:<value>, hue-rotate:<degrees>";

/// Parse a color matrix.
///
/// Accepts either
/// - A preset, optionally with a value: `sepia`, `sepia:0.5`, `hue-rotate:90`
/// - A list of 9, 12, 16 or 20 numbers, or `@file` containing them:
///   - 9: 3x3 RGB matrix, alpha unchanged
///   - 12: 3x4 RGB matrix, the last column is an offset, alpha unchanged
///   - 16: 4x4 RGBA matrix with no offset
///   - 20: the full 4x5 RGBA matrix with offsets
pub fn parse_color_matrix(spec: &str) -> Result<ColorMatrix, String> {
    let spec = read_spec(spec)?;
    let trimmed = spec.trim();

    if trimmed.starts_with(|c: char| c.is_ascii_alphabetic()) {
        let (name, value) = split_option(trimmed);
        let amount = |default: f32| -> Result<f32, String> {
            value.map_or(Ok(default), |v| parse_f32(v, "color matrix value"))
        };
        let required = |what: &str| -> Result<f32, String> {
            let v = value
                .ok_or_else(|| format!("The {name} preset needs a value, e.g. {name}:{what}"))?;
            parse_f32(v, "color matrix value")
        };
        return match name.to_lowercase().as_str() {
            "identity" => Ok(ColorMatrix::identity()),
            "invert" | "negate" => Ok(ColorMatrix::invert()),
            "grayscale" | "greyscale" | "gray" | "grey" => Ok(ColorMatrix::grayscale(amount(1.0)?)),
            "sepia" => Ok(ColorMatrix::sepia(amount(1.0)?)),
            "saturate" => Ok(ColorMatrix::saturate(required("1.5")?)),
            "hue-rotate" | "huerotate" | "hue" => Ok(ColorMatrix::hue_rotate(required("90")?)),
            _ => Err(format!(
                "Unknown color matrix preset {name:?}, known presets are {COLOR_MATRIX_PRESETS}"
            )),
        };
    }

    let v = parse_number_list(trimmed)?;
    let rows = |cols: usize| -> Vec<&[f32]> { v.chunks_exact(cols).collect() };

    let matrix = match v.len() {
        9 => {
            let r = rows(3);
            ColorMatrix::from_rgb(
                [
                    [r[0][0], r[0][1], r[0][2]],
                    [r[1][0], r[1][1], r[1][2]],
                    [r[2][0], r[2][1], r[2][2]],
                ],
                [0.0; 3],
            )
        }
        12 => {
            let r = rows(4);
            ColorMatrix::from_rgb(
                [
                    [r[0][0], r[0][1], r[0][2]],
                    [r[1][0], r[1][1], r[1][2]],
                    [r[2][0], r[2][1], r[2][2]],
                ],
                [r[0][3], r[1][3], r[2][3]],
            )
        }
        16 => {
            let mut m = [[0f32; 5]; 4];
            for (out, row) in m.iter_mut().zip(rows(4)) {
                out[..4].copy_from_slice(row);
            }
            ColorMatrix::new(m)
        }
        20 => ColorMatrix::try_from_slice(&v).expect("length checked"),
        n => {
            return Err(format!(
                "A color matrix needs 9 (3x3 RGB), 12 (3x4 RGB + offset), 16 (4x4 RGBA) or 20 (4x5 RGBA + offset) numbers, got {n}"
            ))
        }
    };
    Ok(matrix)
}

pub const CONVOLVE_PRESETS: &str = "identity, sharpen, edge, emboss, box, gaussian3, gaussian5";

/// Parse a convolution kernel given as a single value.
///
/// Accepts either a preset name, or a list of 9, 25 or 49 numbers (or `@file`),
/// optionally followed by `/divisor`, e.g. `1,2,1,2,4,2,1,2,1/16`.
pub fn parse_convolve(spec: &str) -> Result<Convolve, String> {
    let spec = read_spec(spec)?;
    let trimmed = spec.trim();

    #[rustfmt::skip]
    let (weights, divisor): (Vec<f32>, f32) = match trimmed.to_lowercase().as_str() {
        "identity" => (vec![0., 0., 0., 0., 1., 0., 0., 0., 0.], 1.0),
        "sharpen" => (vec![0., -1., 0., -1., 5., -1., 0., -1., 0.], 1.0),
        "edge" | "laplacian" => (vec![-1., -1., -1., -1., 8., -1., -1., -1., -1.], 1.0),
        "emboss" => (vec![-2., -1., 0., -1., 1., 1., 0., 1., 2.], 1.0),
        "box" => (vec![1.; 9], 9.0),
        "gaussian3" => (vec![1., 2., 1., 2., 4., 2., 1., 2., 1.], 16.0),
        "gaussian5" => (vec![
            1., 4., 6., 4., 1.,
            4., 16., 24., 16., 4.,
            6., 24., 36., 24., 6.,
            4., 16., 24., 16., 4.,
            1., 4., 6., 4., 1.,
        ], 256.0),
        _ if trimmed.starts_with(|c: char| c.is_ascii_alphabetic()) => {
            return Err(format!(
                "Unknown convolution preset {trimmed:?}, known presets are {CONVOLVE_PRESETS}"
            ))
        }
        _ => match trimmed.rsplit_once('/') {
            Some((kernel, div)) => (parse_number_list(kernel)?, parse_f32(div, "divisor")?),
            None => (parse_number_list(trimmed)?, 1.0),
        },
    };
    convolve_from_weights(weights, divisor)
}

pub fn convolve_from_weights(weights: Vec<f32>, divisor: f32) -> Result<Convolve, String> {
    if divisor == 0.0 {
        return Err("Convolution divisor cannot be zero".to_string());
    }
    let len = weights.len();
    Convolve::try_new(weights, 1.0 / divisor).map_err(|_| {
        format!("A convolution kernel needs 9 (3x3), 25 (5x5) or 49 (7x7) numbers, got {len}")
    })
}

/// Parse a pad specification
///
/// `SIZE[:METHOD]` where size is `N` (all sides), `XxY` (left/right x top/bottom) or
/// `L,T,R,B`, and the method is `replicate`, `constant`, or a number between 0 and 1
/// which is a constant fill value.
pub fn parse_pad(spec: &str) -> Result<Pad, String> {
    let (size, method) = split_option(spec);

    let (l, t, r, b) = if size.contains(',') {
        let parts: Vec<&str> = size.split(',').collect();
        if parts.len() != 4 {
            return Err(format!(
                "Pad sides should be left,top,right,bottom e.g. 10,5,10,5, got {size:?}"
            ));
        }
        (
            parse_usize(parts[0], "pad left")?,
            parse_usize(parts[1], "pad top")?,
            parse_usize(parts[2], "pad right")?,
            parse_usize(parts[3], "pad bottom")?,
        )
    } else if let Some((x, y)) = size.split_once(['x', 'X']) {
        let x = parse_usize(x, "pad width")?;
        let y = parse_usize(y, "pad height")?;
        (x, y, x, y)
    } else {
        let n = parse_usize(size, "pad size")?;
        (n, n, n, n)
    };

    let mut pad_method = PadMethod::Constant;
    let mut fill = 0.0;

    match method.map(str::to_lowercase).as_deref() {
        None | Some("constant") => {}
        Some("replicate" | "edge") => pad_method = PadMethod::Replicate,
        Some(value) => {
            fill = parse_f32(value, "pad method or fill value").map_err(|_| {
                format!("Unknown pad method {value:?}, use constant, replicate or a fill value between 0 and 1")
            })?;
            if !(0.0..=1.0).contains(&fill) {
                return Err(format!(
                    "Pad fill value should be between 0 and 1, got {fill}"
                ));
            }
        }
    }
    Ok(Pad::new_sides(l, t, r, b, pad_method).with_fill(fill))
}

pub const TRANSFER_FUNCTIONS: &str = "srgb, rec709, gamma2.2, gamma2.8, smpte428, log100, \
                                      log100-sqrt10, bt1361, smpte240, iec61966, linear, pq, hlg";

pub fn parse_transfer_function(name: &str) -> Result<TransferFunction, String> {
    Ok(match name.trim().to_lowercase().as_str() {
        "srgb" => TransferFunction::Srgb,
        "rec709" | "bt709" => TransferFunction::Rec709,
        "gamma2.2" | "gamma22" => TransferFunction::Gamma2p2,
        "gamma2.8" | "gamma28" => TransferFunction::Gamma2p8,
        "smpte428" => TransferFunction::Smpte428,
        "log100" => TransferFunction::Log100,
        "log100-sqrt10" | "log100sqrt10" => TransferFunction::Log100Sqrt10,
        "bt1361" => TransferFunction::Bt1361,
        "smpte240" => TransferFunction::Smpte240,
        "iec61966" => TransferFunction::Iec61966,
        "linear" => TransferFunction::Linear,
        "pq" | "smpte2084" => TransferFunction::PQ,
        "hlg" => TransferFunction::HLG,
        _ => {
            return Err(format!(
                "Unknown transfer function {name:?}, known functions are {TRANSFER_FUNCTIONS}"
            ))
        }
    })
}

/// Where to place an image during composition
#[derive(Copy, Clone, Debug)]
pub enum Position {
    At(usize, usize),
    Gravity(Gravity),
}

/// Parse `x,y` or a gravity name
pub fn parse_position(spec: &str) -> Result<Position, String> {
    let spec = spec.trim();
    let gravity = match spec.to_lowercase().replace(['-', '_'], "").as_str() {
        "center" | "centre" => Some(Gravity::Center),
        "topleft" | "northwest" => Some(Gravity::TopLeft),
        "topright" | "northeast" => Some(Gravity::TopRight),
        "bottomleft" | "southwest" => Some(Gravity::BottomLeft),
        "bottomright" | "southeast" => Some(Gravity::BottomRight),
        _ => None,
    };
    if let Some(g) = gravity {
        return Ok(Position::Gravity(g));
    }
    match spec.split_once(',') {
        Some((x, y)) => Ok(Position::At(
            parse_usize(x, "x position")?,
            parse_usize(y, "y position")?,
        )),
        None => Err(format!(
            "Position should be x,y (e.g. 100,50) or one of center, top-left, top-right, bottom-left, bottom-right; got {spec:?}"
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_lists() {
        assert_eq!(
            parse_number_list("1, 2;3\n4 -5").unwrap(),
            vec![1., 2., 3., 4., -5.]
        );
        assert!(parse_number_list("1,a").is_err());
    }

    #[test]
    fn color_matrix_sizes() {
        let m = parse_color_matrix("1,0,0;0,1,0;0,0,1").unwrap();
        assert_eq!(m.matrix(), ColorMatrix::identity().matrix());

        let m = parse_color_matrix("-1,0,0,1; 0,-1,0,1; 0,0,-1,1").unwrap();
        assert_eq!(m.matrix(), ColorMatrix::invert().matrix());

        let m = parse_color_matrix("1 0 0 0  0 1 0 0  0 0 1 0  0 0 0 0.5").unwrap();
        assert_eq!(m.matrix()[3], [0., 0., 0., 0.5, 0.]);

        assert!(parse_color_matrix(&"1,".repeat(20)).is_ok());
        assert!(parse_color_matrix("1,2,3").is_err());
    }

    #[test]
    fn color_matrix_presets() {
        assert!(parse_color_matrix("sepia").is_ok());
        assert!(parse_color_matrix("sepia:0.5").is_ok());
        assert!(parse_color_matrix("Hue-Rotate:90").is_ok());
        assert!(parse_color_matrix("saturate").is_err());
        assert!(parse_color_matrix("nope").is_err());
    }

    #[test]
    fn convolve_specs() {
        assert!(parse_convolve("sharpen").is_ok());
        assert!(parse_convolve("gaussian5").is_ok());
        assert!(parse_convolve("1,2,1,2,4,2,1,2,1/16").is_ok());
        assert!(parse_convolve("-1,-1,-1,-1,8,-1,-1,-1,-1").is_ok());
        assert!(parse_convolve("1,2,3").is_err());
        assert!(parse_convolve("1,2,1,2,4,2,1,2,1/0").is_err());
        assert!(parse_convolve("blurry").is_err());
    }

    #[test]
    fn pad_specs() {
        assert!(parse_pad("10").is_ok());
        assert!(parse_pad("10x5").is_ok());
        assert!(parse_pad("1,2,3,4:replicate").is_ok());
        assert!(parse_pad("10:0.5").is_ok());
        assert!(parse_pad("10:2").is_err());
        assert!(parse_pad("10:bogus").is_err());
        assert!(parse_pad("1,2,3").is_err());
    }

    #[test]
    fn positions() {
        assert!(matches!(
            parse_position("10,20").unwrap(),
            Position::At(10, 20)
        ));
        assert!(matches!(
            parse_position("bottom-right").unwrap(),
            Position::Gravity(Gravity::BottomRight)
        ));
        assert!(parse_position("10").is_err());
    }
}
