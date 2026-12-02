/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Parsers for structured CLI operation specifications (`--convolve`, `--pad`,
//! `--color-matrix`, `--composite`, `--linearize`, `--delinearize`).

use std::fs;

use zune_imageprocs::color_matrix::ColorMatrix;
use zune_imageprocs::composite::Gravity;
use zune_imageprocs::convolve::Convolve;
use zune_imageprocs::pad::{Pad, PadMethod};
use zune_imageprocs::transfer_curve::TransferFunction;

/// Placement of a composited overlay on the destination image.
#[derive(Copy, Clone, Debug)]
pub enum Position {
    /// Pixel coordinates `(x, y)` from the top-left corner.
    At(usize, usize),
    /// Named anchor position computed from both images' dimensions.
    Gravity(Gravity),
}

/// Parse a composite position: `x,y` or one of `center`, `top-left`,
/// `top-right`, `bottom-left`, `bottom-right`.
pub fn parse_position(value: &str) -> Result<Position, String> {
    let trimmed = value.trim();
    match trimmed.to_lowercase().as_str() {
        "center" => return Ok(Position::Gravity(Gravity::Center)),
        "top-left" => return Ok(Position::Gravity(Gravity::TopLeft)),
        "top-right" => return Ok(Position::Gravity(Gravity::TopRight)),
        "bottom-left" => return Ok(Position::Gravity(Gravity::BottomLeft)),
        "bottom-right" => return Ok(Position::Gravity(Gravity::BottomRight)),
        _ => {}
    }

    let Some((x_str, y_str)) = trimmed.split_once(',') else {
        return Err(format!(
            "Invalid position {value:?}: expected x,y or one of center, top-left, top-right, bottom-left, bottom-right"
        ));
    };

    let x = x_str
        .trim()
        .parse::<usize>()
        .map_err(|_| format!("Could not parse position x coordinate {x_str:?} in {value:?}"))?;
    let y = y_str
        .trim()
        .parse::<usize>()
        .map_err(|_| format!("Could not parse position y coordinate {y_str:?} in {value:?}"))?;

    Ok(Position::At(x, y))
}

/// Parse a `--pad` specification: `SIZE[:METHOD]`, where `SIZE` is `N`, `XxY`,
/// or `L,T,R,B` and `METHOD` is `constant`, `replicate`, or a fill value in `0.0..=1.0`.
pub fn parse_pad(value: &str) -> Result<Pad, String> {
    let trimmed = value.trim();
    let (size_str, method_opt) = match trimmed.split_once(':') {
        Some((size, method)) => (size.trim(), Some(method.trim())),
        None => (trimmed, None),
    };

    let (left, top, right, bottom) = parse_pad_sides(size_str, value)?;

    let (method, fill) = match method_opt {
        None => (PadMethod::Constant, 0.0),
        Some(m) => match m.to_lowercase().as_str() {
            "constant" => (PadMethod::Constant, 0.0),
            "replicate" => (PadMethod::Replicate, 0.0),
            _ => {
                let fill = m.parse::<f32>().map_err(|_| {
                    format!(
                        "Unknown pad method {m:?} in {value:?}: expected constant, replicate, or a value between 0.0 and 1.0"
                    )
                })?;
                if !fill.is_finite() || !(0.0..=1.0).contains(&fill) {
                    return Err(format!(
                        "Pad fill value must be between 0.0 and 1.0, got {fill} in {value:?}"
                    ));
                }
                (PadMethod::Constant, fill)
            }
        },
    };

    Ok(Pad::new_sides(left, top, right, bottom, method).with_fill(fill))
}

fn parse_pad_sides(size_str: &str, full: &str) -> Result<(usize, usize, usize, usize), String> {
    if size_str.contains(',') {
        let parts = size_str
            .split(',')
            .map(|p| {
                p.trim()
                    .parse::<usize>()
                    .map_err(|_| format!("Could not parse pad side {p:?} in {full:?}"))
            })
            .collect::<Result<Vec<usize>, String>>()?;
        let [l, t, r, b] = parts[..] else {
            return Err(format!(
                "Pad sides must have 4 values L,T,R,B, got {size_str:?} in {full:?}"
            ));
        };
        Ok((l, t, r, b))
    } else if let Some((x_str, y_str)) = size_str.split_once(['x', 'X']) {
        let x = x_str
            .trim()
            .parse::<usize>()
            .map_err(|_| format!("Could not parse horizontal pad {x_str:?} in {full:?}"))?;
        let y = y_str
            .trim()
            .parse::<usize>()
            .map_err(|_| format!("Could not parse vertical pad {y_str:?} in {full:?}"))?;
        Ok((x, y, x, y))
    } else {
        let n = size_str
            .parse::<usize>()
            .map_err(|_| format!("Could not parse pad size {size_str:?} in {full:?}"))?;
        Ok((n, n, n, n))
    }
}

/// Parse a transfer function name for `--linearize` / `--delinearize`.
pub fn parse_transfer_function(value: &str) -> Result<TransferFunction, String> {
    match value.trim().to_lowercase().as_str() {
        "srgb" => Ok(TransferFunction::Srgb),
        "rec709" => Ok(TransferFunction::Rec709),
        "gamma2.2" | "gamma2p2" => Ok(TransferFunction::Gamma2p2),
        "gamma2.8" | "gamma2p8" => Ok(TransferFunction::Gamma2p8),
        "smpte428" => Ok(TransferFunction::Smpte428),
        "log100" => Ok(TransferFunction::Log100),
        "log100-sqrt10" | "log100sqrt10" => Ok(TransferFunction::Log100Sqrt10),
        "bt1361" => Ok(TransferFunction::Bt1361),
        "smpte240" => Ok(TransferFunction::Smpte240),
        "iec61966" => Ok(TransferFunction::Iec61966),
        "linear" => Ok(TransferFunction::Linear),
        "pq" => Ok(TransferFunction::PQ),
        "hlg" => Ok(TransferFunction::HLG),
        _ => Err(format!(
            "Unknown transfer function {value:?}: expected one of srgb, rec709, gamma2.2, gamma2.8, smpte428, log100, log100-sqrt10, bt1361, smpte240, iec61966, linear, pq, hlg"
        )),
    }
}

/// Build a [`Convolve`] operation from validated weights and scale factor.
pub fn convolve_from_weights(weights: Vec<f32>, scale: f32) -> Result<Convolve, String> {
    if !scale.is_finite() {
        return Err(format!("Convolve scale must be finite, got {scale}"));
    }
    if weights.iter().any(|w| !w.is_finite()) {
        return Err("Convolve weights must all be finite numbers".to_string());
    }
    Convolve::try_new(weights, scale).map_err(|e| e.to_string())
}

/// Parse a `--convolve` specification: preset name, `@FILE`, or a list of 9, 25,
/// or 49 numbers optionally followed by `/DIVISOR`.
pub fn parse_convolve(value: &str) -> Result<Convolve, String> {
    let trimmed = value.trim();
    match trimmed.to_lowercase().as_str() {
        "identity" => {
            return convolve_from_weights(
                vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0],
                1.0,
            );
        }
        "sharpen" => {
            return convolve_from_weights(
                vec![0.0, -1.0, 0.0, -1.0, 5.0, -1.0, 0.0, -1.0, 0.0],
                1.0,
            );
        }
        "edge" => {
            return convolve_from_weights(
                vec![-1.0, -1.0, -1.0, -1.0, 8.0, -1.0, -1.0, -1.0, -1.0],
                1.0,
            );
        }
        "emboss" => {
            return convolve_from_weights(
                vec![-2.0, -1.0, 0.0, -1.0, 1.0, 1.0, 0.0, 1.0, 2.0],
                1.0,
            );
        }
        "box" => {
            return convolve_from_weights(vec![1.0; 9], 1.0 / 9.0);
        }
        "gaussian3" => {
            return convolve_from_weights(
                vec![1.0, 2.0, 1.0, 2.0, 4.0, 2.0, 1.0, 2.0, 1.0],
                1.0 / 16.0,
            );
        }
        "gaussian5" => {
            return convolve_from_weights(
                vec![
                    1.0, 4.0, 6.0, 4.0, 1.0,
                    4.0, 16.0, 24.0, 16.0, 4.0,
                    6.0, 24.0, 36.0, 24.0, 6.0,
                    4.0, 16.0, 24.0, 16.0, 4.0,
                    1.0, 4.0, 6.0, 4.0, 1.0,
                ],
                1.0 / 256.0,
            );
        }
        _ => {}
    }

    let raw = load_spec_text(trimmed)?;
    let (weights_str, scale) = match raw.split_once('/') {
        Some((w, d)) => {
            let divisor = d
                .trim()
                .parse::<f32>()
                .map_err(|_| format!("Could not parse convolve divisor {d:?} as a number"))?;
            if !divisor.is_finite() || divisor == 0.0 {
                return Err(format!(
                    "Convolve divisor must be a finite non-zero number, got {divisor}"
                ));
            }
            (w, 1.0 / divisor)
        }
        None => (raw.as_str(), 1.0),
    };

    let weights = parse_f32_list(weights_str, "convolve")?;
    convolve_from_weights(weights, scale)
}

/// Parse a `--color-matrix` specification: preset (`identity`, `invert`,
/// `grayscale[:AMOUNT]`, `sepia[:AMOUNT]`, `saturate:VALUE`, `hue-rotate:DEGREES`),
/// `@FILE`, or 9, 12, 16, or 20 numbers.
pub fn parse_color_matrix(value: &str) -> Result<ColorMatrix, String> {
    let trimmed = value.trim();

    if !trimmed.starts_with('@') {
        let (head, arg) = match trimmed.split_once(':') {
            Some((h, a)) => (h.trim(), Some(a.trim())),
            None => (trimmed, None),
        };
        match head.to_lowercase().as_str() {
            "identity" => {
                if arg.is_some() {
                    return Err("Color matrix preset 'identity' does not take a value".to_string());
                }
                return Ok(ColorMatrix::identity());
            }
            "invert" => {
                if arg.is_some() {
                    return Err("Color matrix preset 'invert' does not take a value".to_string());
                }
                return Ok(ColorMatrix::invert());
            }
            "grayscale" => {
                let amount = parse_optional_unit_amount("grayscale", arg)?;
                return Ok(ColorMatrix::grayscale(amount));
            }
            "sepia" => {
                let amount = parse_optional_unit_amount("sepia", arg)?;
                return Ok(ColorMatrix::sepia(amount));
            }
            "saturate" => {
                let raw = arg.ok_or_else(|| {
                    "Color matrix preset 'saturate' requires a value, e.g. saturate:1.5".to_string()
                })?;
                let s = raw.parse::<f32>().map_err(|_| {
                    format!("Could not parse saturate value {raw:?} as a number")
                })?;
                if !s.is_finite() || s < 0.0 {
                    return Err(format!(
                        "Color matrix saturate value must be finite and non-negative, got {s}"
                    ));
                }
                return Ok(ColorMatrix::saturate(s));
            }
            "hue-rotate" => {
                let raw = arg.ok_or_else(|| {
                    "Color matrix preset 'hue-rotate' requires degrees, e.g. hue-rotate:90"
                        .to_string()
                })?;
                let deg = raw.parse::<f32>().map_err(|_| {
                    format!("Could not parse hue-rotate degrees {raw:?} as a number")
                })?;
                if !deg.is_finite() {
                    return Err(format!(
                        "Color matrix hue-rotate degrees must be finite, got {deg}"
                    ));
                }
                return Ok(ColorMatrix::hue_rotate(deg));
            }
            _ => {}
        }
    }

    let raw = load_spec_text(trimmed)?;
    let nums = parse_f32_list(&raw, "color-matrix")?;

    match nums.len() {
        9 => Ok(ColorMatrix::from_rgb(
            [
                [nums[0], nums[1], nums[2]],
                [nums[3], nums[4], nums[5]],
                [nums[6], nums[7], nums[8]],
            ],
            [0.0; 3],
        )),
        12 => Ok(ColorMatrix::from_rgb(
            [
                [nums[0], nums[1], nums[2]],
                [nums[4], nums[5], nums[6]],
                [nums[8], nums[9], nums[10]],
            ],
            [nums[3], nums[7], nums[11]],
        )),
        16 => Ok(ColorMatrix::new([
            [nums[0], nums[1], nums[2], nums[3], 0.0],
            [nums[4], nums[5], nums[6], nums[7], 0.0],
            [nums[8], nums[9], nums[10], nums[11], 0.0],
            [nums[12], nums[13], nums[14], nums[15], 0.0],
        ])),
        20 => Ok(ColorMatrix::try_from_slice(&nums).unwrap()),
        n => Err(format!(
            "Color matrix expects 9, 12, 16 or 20 numbers (or a preset), got {n}"
        )),
    }
}

fn parse_optional_unit_amount(name: &str, arg: Option<&str>) -> Result<f32, String> {
    let Some(raw) = arg else {
        return Ok(1.0);
    };
    let amount = raw
        .parse::<f32>()
        .map_err(|_| format!("Could not parse {name} amount {raw:?} as a number"))?;
    if !amount.is_finite() || !(0.0..=1.0).contains(&amount) {
        return Err(format!(
            "Color matrix {name} amount must be between 0.0 and 1.0, got {amount}"
        ));
    }
    Ok(amount)
}

fn load_spec_text(spec: &str) -> Result<String, String> {
    if let Some(path) = spec.strip_prefix('@') {
        let path = path.trim();
        if path.is_empty() {
            return Err("Expected a file path after '@'".to_string());
        }
        let content = fs::read_to_string(path)
            .map_err(|e| format!("Could not read {path:?}: {e}"))?;
        let stripped = content
            .lines()
            .map(|line| match line.split_once('#') {
                Some((before, _)) => before,
                None => line,
            })
            .collect::<Vec<&str>>()
            .join("\n");
        Ok(stripped)
    } else {
        Ok(spec.to_string())
    }
}

fn parse_f32_list(raw: &str, context: &str) -> Result<Vec<f32>, String> {
    let mut values = Vec::new();
    for token in raw.split(|c: char| c == ',' || c == ';' || c.is_whitespace()) {
        if token.is_empty() {
            continue;
        }
        let v = token
            .parse::<f32>()
            .map_err(|_| format!("Could not parse {context} value {token:?} as a number"))?;
        if !v.is_finite() {
            return Err(format!(
                "{context} values must be finite numbers, got {token:?}"
            ));
        }
        values.push(v);
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_parses_coordinates_and_gravity() {
        assert!(matches!(parse_position("100,50"), Ok(Position::At(100, 50))));
        assert!(matches!(
            parse_position("center"),
            Ok(Position::Gravity(Gravity::Center))
        ));
        assert!(matches!(
            parse_position("Bottom-Right"),
            Ok(Position::Gravity(Gravity::BottomRight))
        ));
        assert!(parse_position("100").is_err());
        assert!(parse_position("1,2,3").is_err());
        assert!(parse_position("unknown").is_err());
    }

    #[test]
    fn pad_parses_sizes_and_methods() {
        assert!(parse_pad("10").is_ok());
        assert!(parse_pad("20x10:1.0").is_ok());
        assert!(parse_pad("0,0,0,50").is_ok());
        assert!(parse_pad("8:replicate").is_ok());
        assert!(parse_pad("4:constant").is_ok());
        assert!(parse_pad("4:1.5").is_err());
        assert!(parse_pad("4:-0.1").is_err());
        assert!(parse_pad("1,2,3").is_err());
    }

    #[test]
    fn transfer_function_parses_all_documented_names() {
        assert_eq!(parse_transfer_function("srgb"), Ok(TransferFunction::Srgb));
        assert_eq!(
            parse_transfer_function("rec709"),
            Ok(TransferFunction::Rec709)
        );
        assert_eq!(
            parse_transfer_function("gamma2.2"),
            Ok(TransferFunction::Gamma2p2)
        );
        assert_eq!(
            parse_transfer_function("gamma2.8"),
            Ok(TransferFunction::Gamma2p8)
        );
        assert_eq!(
            parse_transfer_function("smpte428"),
            Ok(TransferFunction::Smpte428)
        );
        assert_eq!(
            parse_transfer_function("log100"),
            Ok(TransferFunction::Log100)
        );
        assert_eq!(
            parse_transfer_function("log100-sqrt10"),
            Ok(TransferFunction::Log100Sqrt10)
        );
        assert_eq!(
            parse_transfer_function("bt1361"),
            Ok(TransferFunction::Bt1361)
        );
        assert_eq!(
            parse_transfer_function("smpte240"),
            Ok(TransferFunction::Smpte240)
        );
        assert_eq!(
            parse_transfer_function("iec61966"),
            Ok(TransferFunction::Iec61966)
        );
        assert_eq!(
            parse_transfer_function("linear"),
            Ok(TransferFunction::Linear)
        );
        assert_eq!(parse_transfer_function("pq"), Ok(TransferFunction::PQ));
        assert_eq!(parse_transfer_function("hlg"), Ok(TransferFunction::HLG));
        assert!(parse_transfer_function("nope").is_err());
    }

    #[test]
    fn convolve_parses_presets_and_lists() {
        for preset in [
            "identity",
            "sharpen",
            "edge",
            "emboss",
            "box",
            "gaussian3",
            "gaussian5",
        ] {
            assert!(parse_convolve(preset).is_ok(), "preset {preset} failed");
        }
        assert!(parse_convolve("1,2,1; 2,4,2; 1,2,1 / 16").is_ok());
        assert!(parse_convolve("1,2,1; 2,4,2; 1,2,1 / 0").is_err());
        assert!(parse_convolve("1,2,3").is_err());
    }

    #[test]
    fn color_matrix_parses_presets_and_layouts() {
        assert_eq!(
            parse_color_matrix("identity").unwrap().matrix(),
            ColorMatrix::identity().matrix()
        );
        assert_eq!(
            parse_color_matrix("invert").unwrap().matrix(),
            ColorMatrix::invert().matrix()
        );
        assert_eq!(
            parse_color_matrix("sepia:0.4").unwrap().matrix(),
            ColorMatrix::sepia(0.4).matrix()
        );
        assert_eq!(
            parse_color_matrix("grayscale").unwrap().matrix(),
            ColorMatrix::grayscale(1.0).matrix()
        );
        assert_eq!(
            parse_color_matrix("saturate:1.5").unwrap().matrix(),
            ColorMatrix::saturate(1.5).matrix()
        );
        assert_eq!(
            parse_color_matrix("hue-rotate:120").unwrap().matrix(),
            ColorMatrix::hue_rotate(120.0).matrix()
        );

        let swap = parse_color_matrix("0,0,1; 0,1,0; 1,0,0").unwrap();
        assert_eq!(
            swap.matrix(),
            &[
                [0.0, 0.0, 1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0, 0.0, 0.0],
                [0.0, 0.0, 0.0, 1.0, 0.0],
            ]
        );

        let invert_3x4 = parse_color_matrix("-1,0,0,1; 0,-1,0,1; 0,0,-1,1").unwrap();
        assert_eq!(invert_3x4.matrix(), ColorMatrix::invert().matrix());

        let m16 = parse_color_matrix(
            "1,0,0,0; 0,1,0,0; 0,0,1,0; 0,0,0,0.5",
        )
        .unwrap();
        assert_eq!(m16.matrix()[3], [0.0, 0.0, 0.0, 0.5, 0.0]);

        let m20 = parse_color_matrix(
            "1,0,0,0,0.1; 0,1,0,0,0.2; 0,0,1,0,0.3; 0,0,0,1,0.4",
        )
        .unwrap();
        assert_eq!(m20.matrix()[0][4], 0.1);
        assert_eq!(m20.matrix()[3][4], 0.4);

        assert!(parse_color_matrix("saturate").is_err());
        assert!(parse_color_matrix("hue-rotate").is_err());
        assert!(parse_color_matrix("sepia:1.5").is_err());
        assert!(parse_color_matrix("1,2,3").is_err());
    }

    #[test]
    fn spec_files_strip_comments() {
        let dir = std::env::temp_dir();
        let pid = std::process::id();

        let conv_path = dir.join(format!("zune_spec_convolve_{pid}.txt"));
        fs::write(
            &conv_path,
            "# 3x3 gaussian\n1 2 1 # top row\n2 4 2\n1 2 1 / 16 # normalized\n",
        )
        .unwrap();
        let conv_res = parse_convolve(&format!("@{}", conv_path.display()));
        let _ = fs::remove_file(&conv_path);
        conv_res.expect("convolve @file failed");

        let cm_path = dir.join(format!("zune_spec_matrix_{pid}.txt"));
        fs::write(
            &cm_path,
            "# swap R and B\n0, 0, 1 # red\n0, 1, 0 # green\n1, 0, 0 # blue\n",
        )
        .unwrap();
        let cm_res = parse_color_matrix(&format!("@{}", cm_path.display()));
        let _ = fs::remove_file(&cm_path);
        let cm = cm_res.expect("color-matrix @file failed");
        assert_eq!(cm.matrix()[0][2], 1.0);
        assert_eq!(cm.matrix()[2][0], 1.0);
    }
}
