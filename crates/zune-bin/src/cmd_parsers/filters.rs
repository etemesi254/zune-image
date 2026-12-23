/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use log::debug;
use zune_image::traits::OperationsTrait;
use zune_imageprocs::affine::AffineTransform;
use zune_imageprocs::bilateral_blur::BilateralBlur;
use zune_imageprocs::bilateral_filter::BilateralFilter;
use zune_imageprocs::blur::Blur;
use zune_imageprocs::box_blur::BoxBlur;
use zune_imageprocs::color_transform::{ColorProfiles, ColorTransform};
use zune_imageprocs::despeckle::Despeckle;
use zune_imageprocs::edge::{Edge, Emboss};
use zune_imageprocs::hald_clut::HaldClut;
use zune_imageprocs::median::MedianBlur;
use zune_imageprocs::scharr::Scharr;
use zune_imageprocs::sharpen::Sharpen;
use zune_imageprocs::sobel::Sobel;
use zune_imageprocs::spatial::SpatialOps;
use zune_imageprocs::spatial_ops::SpatialOperations;

use crate::cmd_parsers::spec::{convolve_from_weights, parse_convolve};

#[allow(clippy::type_complexity)]
pub fn parse_options(
    argument: &str, args: &clap::ArgMatches,
) -> Result<Vec<(usize, Box<dyn OperationsTrait>)>, String> {
    let mut parsed_ops: Vec<(usize, Box<dyn OperationsTrait>)> = Vec::new();

    if argument == "box-blur" {
        let values = args.get_many::<usize>(argument).unwrap();
        let indices = args.indices_of(argument).unwrap();
        for (radius, idx) in values.zip(indices) {
            debug!("Parsed box blur filter with radius {radius} at {idx}");
            parsed_ops.push((idx, Box::new(BoxBlur::new(*radius))));
        }
    } else if argument == "blur" {
        let values = args.get_many::<f32>(argument).unwrap();
        let indices = args.indices_of(argument).unwrap();
        for (sigma, idx) in values.zip(indices) {
            debug!("Parsed gaussian blur filter with sigma {sigma} at {idx}");
            parsed_ops.push((idx, Box::new(Blur::new(*sigma))));
        }
    } else if argument == "sharpen" {
        let values: Vec<f32> = args.get_many::<f32>(argument).unwrap().copied().collect();
        let indices: Vec<usize> = args.indices_of(argument).unwrap().collect();

        for (chunk, idx_chunk) in values.chunks(3).zip(indices.chunks(3)) {
            let sigma_f32 = chunk[0];
            let threshold_u16 = chunk[1];
            let percentage = chunk[2].clamp(0.0, 100.0) as u8;

            debug!("Parsed unsharpen filter with sigma={sigma_f32} and threshold={threshold_u16} at {}", idx_chunk[0]);
            parsed_ops.push((
                idx_chunk[0],
                Box::new(Sharpen::new(sigma_f32, threshold_u16 as u16, percentage)),
            ));
        }
    } else if argument == "mean-blur" {
        let values = args.get_many::<usize>(argument).unwrap();
        let indices = args.indices_of(argument).unwrap();
        for (radius, idx) in values.zip(indices) {
            debug!("Parsed mean blur filter with radius {radius} at {idx}");
            parsed_ops.push((
                idx,
                Box::new(SpatialOps::new(*radius, SpatialOperations::Mean)),
            ));
        }
    } else if argument == "sobel" {
        if let Some(indices) = args.indices_of(argument) {
            for idx in indices {
                debug!("Parsed sobel filter at {idx}");
                parsed_ops.push((idx, Box::new(Sobel::new())));
            }
        }
    } else if argument == "scharr" {
        if let Some(indices) = args.indices_of(argument) {
            for idx in indices {
                debug!("Parsed scharr filter at {idx}");
                parsed_ops.push((idx, Box::new(Scharr::new())));
            }
        }
    } else if argument == "convolve" {
        let occurrences = args.get_occurrences::<String>(argument).unwrap();
        let mut indices = args.indices_of(argument).unwrap();

        for occurrence in occurrences {
            let values: Vec<&String> = occurrence.collect();
            // indices are per value, the first one marks where this occurrence starts
            let idx = indices.next().unwrap();
            for _ in 1..values.len() {
                indices.next();
            }
            let convolve = if let [single] = values[..] {
                parse_convolve(single)?
            } else {
                // older form, one number per argument
                let weights = values
                    .iter()
                    .map(|x| {
                        x.parse::<f32>().map_err(|_| {
                            format!("Could not parse convolve value {x:?} as a number")
                        })
                    })
                    .collect::<Result<Vec<f32>, String>>()?;
                convolve_from_weights(weights, 1.0)?
            };
            debug!("Parsed convolution filter at {idx}");
            parsed_ops.push((idx, Box::new(convolve)));
        }
    } else if argument == "median-blur" {
        let values = args.get_many::<usize>(argument).unwrap();
        let indices = args.indices_of(argument).unwrap();
        for (radius, idx) in values.zip(indices) {
            debug!("Parsed median blur with radius {radius} at {idx}");
            parsed_ops.push((idx, Box::new(MedianBlur::new(*radius))));
        }
    } else if argument == "color-transform" {
        let values = args.get_many::<String>(argument).unwrap();
        let indices = args.indices_of(argument).unwrap();
        for (value, idx) in values.zip(indices) {
            let color_profile = match value.to_lowercase().as_str() {
                "rgb" => ColorProfiles::sRGB,
                "adobe-rgb" => ColorProfiles::AdobeRgb,
                "display-p3" => ColorProfiles::DisplayP3,
                "display-p3-pq" => ColorProfiles::DisplayP3PQ,
                "bt-2020" => ColorProfiles::Bt2020,
                "dci-p3" => ColorProfiles::DciP3,
                "lab" => ColorProfiles::LAB,
                "aces-sg-linear" => ColorProfiles::ACEScgLinear,
                _ => return Err(format!("Unknown color profile: {value}")),
            };
            debug!("Parsed color transform operation at {idx}");
            parsed_ops.push((idx, Box::new(ColorTransform::new(color_profile))));
        }
    } else if argument == "affine-transform" {
        let values: Vec<&f32> = args.get_many::<f32>(argument).unwrap().collect();
        let indices: Vec<usize> = args.indices_of(argument).unwrap().collect();

        for (chunk, idx_chunk) in values.chunks(6).zip(indices.chunks(6)) {
            debug!("Parsed affine transform operation at {}", idx_chunk[0]);
            parsed_ops.push((
                idx_chunk[0],
                Box::new(AffineTransform::new(
                    *chunk[0], *chunk[1], *chunk[2], *chunk[3], *chunk[4], *chunk[5],
                )),
            ));
        }
    } else if argument == "bilateral" {
        let values = args.get_many::<String>(argument).unwrap();
        let indices = args.indices_of(argument).unwrap();
        for (value, idx) in values.zip(indices) {
            match parse_bilateral(value) {
                Ok(filter) => {
                    debug!("Parsed bilateral filter operation at {idx}");
                    parsed_ops.push((idx, Box::new(filter)));
                }
                Err(e) => return Err(e),
            }
        }
    } else if argument == "edge" {
        let values = args.get_many::<f64>(argument).unwrap();
        let indices = args.indices_of(argument).unwrap();
        for (radius, idx) in values.zip(indices) {
            debug!("Parsed edge with radius {radius} at {idx}");
            parsed_ops.push((idx, Box::new(Edge::new(*radius))));
        }
    } else if argument == "emboss" {
        let values = args.get_many::<String>(argument).unwrap();
        let indices = args.indices_of(argument).unwrap();
        for (value, idx) in values.zip(indices) {
            let (radius, sigma) = match numbers(value, "--emboss")?[..] {
                [radius] => (radius, 1.0),
                [radius, sigma] => (radius, sigma),
                _ => return Err(format!("--emboss expects RADIUS[,SIGMA], got {value:?}")),
            };
            debug!("Parsed emboss with radius {radius} and sigma {sigma} at {idx}");
            parsed_ops.push((idx, Box::new(Emboss::new(radius, sigma))));
        }
    } else if argument == "despeckle" {
        if let Some(indices) = args.indices_of(argument) {
            for idx in indices {
                debug!("Parsed despeckle at {idx}");
                parsed_ops.push((idx, Box::new(Despeckle::new())));
            }
        }
    } else if argument == "bilateral-blur" {
        let values = args.get_many::<String>(argument).unwrap();
        let indices = args.indices_of(argument).unwrap();
        for (value, idx) in values.zip(indices) {
            let n = numbers(value, "--bilateral-blur")?;
            let whole = |v: f64| {
                if v >= 1.0 && v.fract() == 0.0 {
                    Ok(v as usize)
                } else {
                    Err(format!("--bilateral-blur sizes must be positive whole numbers, got {value:?}"))
                }
            };
            let (width, height, sigmas) = match n[..] {
                [w] => (whole(w)?, whole(w)?, None),
                [w, h] => (whole(w)?, whole(h)?, None),
                [w, h, i, s] => (whole(w)?, whole(h)?, Some((i, s))),
                _ => {
                    return Err(format!(
                        "--bilateral-blur expects WIDTH[,HEIGHT[,INTENSITY,SPATIAL]], got {value:?}"
                    ))
                }
            };
            let diagonal = ((width * width + height * height) as f64).sqrt();
            let (intensity, spatial) = sigmas.unwrap_or((diagonal, 0.25 * diagonal));
            debug!("Parsed bilateral blur {width}x{height} at {idx}");
            parsed_ops.push((
                idx,
                Box::new(BilateralBlur::new(width, height).with_sigmas(intensity, spatial)),
            ));
        }
    } else if argument == "hald-clut" {
        if let Some(indices) = args.indices_of(argument) {
            for idx in indices {
                debug!("Parsed hald-clut filter at {idx}");
                parsed_ops.push((idx, Box::new(HaldClut::new())));
            }
        }
    }

    Ok(parsed_ops)
}

/// Parses a comma-separated string into a BilateralFilter.
/// Expected format: "d,sigma_color,sigma_space"
pub fn parse_bilateral(values: &str) -> Result<BilateralFilter, String> {
    let parts: Vec<&str> = values.split(',').collect();

    if parts.len() != 3 {
        return Err("Invalid format. Expected exactly 3 comma-separated values: d,sigma_color,sigma_space (e.g., '9,75.0,75.0').".to_string());
    }

    let d = parts[0].trim().parse::<i32>().map_err(|_| {
        format!(
            "Failed to parse 'd' (diameter) from '{}' as an integer.",
            parts[0]
        )
    })?;

    let sigma_color = parts[1].trim().parse::<f32>().map_err(|_| {
        format!(
            "Failed to parse 'sigma_color' from '{}' as a float.",
            parts[1]
        )
    })?;

    let sigma_space = parts[2].trim().parse::<f32>().map_err(|_| {
        format!(
            "Failed to parse 'sigma_space' from '{}' as a float.",
            parts[2]
        )
    })?;

    Ok(BilateralFilter::new(d, sigma_color, sigma_space))
}

/// Numbers separated by commas
fn numbers(value: &str, option: &str) -> Result<Vec<f64>, String> {
    value
        .split(',')
        .map(|x| {
            x.trim()
                .parse::<f64>()
                .map_err(|_| format!("Could not parse {x:?} in {option} {value:?} as a number"))
        })
        .collect()
}
