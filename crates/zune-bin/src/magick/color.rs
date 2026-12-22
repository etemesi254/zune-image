/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! ImageMagick color arguments, e.g. for `-background` and `-bordercolor`.

use zune_imageprocs::draw::color;
pub use zune_imageprocs::draw::color::Rgba;

pub fn parse_color(spec: &str) -> Result<Rgba, String> {
    color::parse_color(spec).map_err(|e| e.to_string())
}
