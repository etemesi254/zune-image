/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! ImageMagick geometry strings, gravity and positioning.

/// An `+X+Y` offset
pub type Offset = (i64, i64);

/// Split a geometry like `100x50+10-5` into its size part (`100x50`) and offset (`10, -5`).
///
/// The offset is optional, and a geometry can be offset only (`+10+20`).
pub fn split_offset(geometry: &str) -> Result<(&str, Option<Offset>), String> {
    let g = geometry.trim();
    // the offset starts at the first + or - that is followed by digits and
    // another signed number, e.g. "+10+20" or "-5+3"
    let bytes = g.as_bytes();
    for start in 0..bytes.len() {
        if bytes[start] != b'+' && bytes[start] != b'-' {
            continue;
        }
        let rest = &g[start..];
        if let Some(offset) = parse_offset(rest) {
            return Ok((&g[..start], Some(offset)));
        }
    }
    Ok((g, None))
}

/// Parse `+X+Y`, `-X+Y`, etc.
fn parse_offset(s: &str) -> Option<(i64, i64)> {
    let second = s[1..].find(['+', '-'])? + 1;
    let x = s[..second].parse::<i64>().ok()?;
    let y = s[second..].parse::<i64>().ok()?;
    Some((x, y))
}

/// A `WxH` size, where either part may be missing (`100`, `x50`) and
/// either may be a percentage of the current size.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Size {
    pub width: Option<f64>,
    pub height: Option<f64>,
    pub percent: bool,
}

impl Size {
    /// Resolve against the current image size. Missing parts take the other
    /// value (`10` is `10x10`), as ImageMagick does for crop, border and extent.
    pub fn resolve(&self, cur_w: usize, cur_h: usize) -> (usize, usize) {
        let w = self.width.or(self.height).unwrap_or(0.0);
        let h = self.height.or(self.width).unwrap_or(0.0);
        if self.percent {
            (
                (cur_w as f64 * w / 100.0).round() as usize,
                (cur_h as f64 * h / 100.0).round() as usize,
            )
        } else {
            (w.round() as usize, h.round() as usize)
        }
    }
}

/// Parse the size part of a geometry, ignoring `!<>^` flags.
pub fn parse_size(size: &str) -> Result<Size, String> {
    let s = size.trim().trim_end_matches(['!', '<', '>', '^']);
    let percent = s.contains('%');
    let s = s.replace('%', "");
    let parse = |v: &str| -> Result<Option<f64>, String> {
        if v.is_empty() {
            Ok(None)
        } else {
            v.parse::<f64>()
                .map(Some)
                .map_err(|_| format!("invalid geometry `{size}`"))
        }
    };
    let (w, h) = match s.split_once(['x', 'X']) {
        Some((w, h)) => (parse(w)?, parse(h)?),
        None => (parse(&s)?, None),
    };
    if w.is_none() && h.is_none() {
        return Err(format!("invalid geometry `{size}`"));
    }
    Ok(Size {
        width: w,
        height: h,
        percent,
    })
}

/// Parse `radius[xsigma][+gain][+threshold]` style arguments, as used by
/// `-blur`, `-sharpen` and `-unsharp`. Returns all the numbers found.
pub fn parse_radius_sigma(arg: &str) -> Result<(f64, Option<f64>, Vec<f64>), String> {
    let err = || format!("invalid argument `{arg}`, expected radius[xsigma]");
    let mut parts = arg.trim().split('+');
    let first = parts.next().ok_or_else(err)?;
    let (radius, sigma) = match first.split_once(['x', 'X']) {
        Some((r, s)) => (
            if r.is_empty() { 0.0 } else { r.parse().map_err(|_| err())? },
            Some(s.parse().map_err(|_| err())?),
        ),
        None => (first.parse().map_err(|_| err())?, None),
    };
    let rest = parts
        .map(|x| x.trim_end_matches('%').parse::<f64>().map_err(|_| err()))
        .collect::<Result<Vec<_>, _>>()?;
    Ok((radius, sigma, rest))
}

/// ImageMagick gravity, which decides what an offset is relative to.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Default)]
pub enum Gravity {
    #[default]
    NorthWest,
    North,
    NorthEast,
    West,
    Center,
    East,
    SouthWest,
    South,
    SouthEast,
}

impl Gravity {
    pub fn parse(s: &str) -> Result<Gravity, String> {
        Ok(match s.to_lowercase().as_str() {
            "northwest" | "none" | "forget" => Gravity::NorthWest,
            "north" => Gravity::North,
            "northeast" => Gravity::NorthEast,
            "west" => Gravity::West,
            "center" | "centre" => Gravity::Center,
            "east" => Gravity::East,
            "southwest" => Gravity::SouthWest,
            "south" => Gravity::South,
            "southeast" => Gravity::SouthEast,
            _ => return Err(format!("unrecognized gravity type `{s}`")),
        })
    }

    /// Top left position of an `inner` box placed inside an `outer` box.
    ///
    /// As in ImageMagick, the offset moves the box inwards from the edge the
    /// gravity points to, so `+10+10` with SouthEast is 10 pixels from the
    /// bottom right corner.
    pub fn place(
        self, outer: (usize, usize), inner: (usize, usize), offset: (i64, i64),
    ) -> (i64, i64) {
        let (ow, oh) = (outer.0 as i64, outer.1 as i64);
        let (iw, ih) = (inner.0 as i64, inner.1 as i64);
        let (ox, oy) = offset;

        let x = match self {
            Gravity::NorthWest | Gravity::West | Gravity::SouthWest => ox,
            Gravity::North | Gravity::Center | Gravity::South => (ow - iw) / 2 + ox,
            Gravity::NorthEast | Gravity::East | Gravity::SouthEast => ow - iw - ox,
        };
        let y = match self {
            Gravity::NorthWest | Gravity::North | Gravity::NorthEast => oy,
            Gravity::West | Gravity::Center | Gravity::East => (oh - ih) / 2 + oy,
            Gravity::SouthWest | Gravity::South | Gravity::SouthEast => oh - ih - oy,
        };
        (x, y)
    }
}

/// Parse an index list like `0`, `-1`, `0,2`, `1-3` into absolute indices for a
/// list of `len` images. Negative indices count from the end.
pub fn parse_index_list(spec: &str, len: usize) -> Result<Vec<usize>, String> {
    let resolve = |s: &str| -> Result<usize, String> {
        let v = s
            .trim()
            .parse::<i64>()
            .map_err(|_| format!("invalid image index `{s}`"))?;
        let idx = if v < 0 { len as i64 + v } else { v };
        if idx < 0 || idx >= len as i64 {
            return Err(format!(
                "image index {v} is out of range, there are {len} images"
            ));
        }
        Ok(idx as usize)
    };

    let mut out = vec![];
    for part in spec.split(',') {
        let part = part.trim();
        // a range is "a-b", where a may itself be negative ("-3--1")
        let range_split = part
            .char_indices()
            .skip(1)
            .find(|&(_, c)| c == '-')
            .map(|(i, _)| i);
        match range_split {
            Some(i) => {
                let (a, b) = (resolve(&part[..i])?, resolve(&part[i + 1..])?);
                if a <= b {
                    out.extend(a..=b);
                } else {
                    out.extend((b..=a).rev());
                }
            }
            None => out.push(resolve(part)?),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets() {
        assert_eq!(
            split_offset("100x50+10+20").unwrap(),
            ("100x50", Some((10, 20)))
        );
        assert_eq!(
            split_offset("100x50-10+5").unwrap(),
            ("100x50", Some((-10, 5)))
        );
        assert_eq!(split_offset("+3-4").unwrap(), ("", Some((3, -4))));
        assert_eq!(split_offset("50%").unwrap(), ("50%", None));
    }

    #[test]
    fn sizes() {
        let s = parse_size("100x50").unwrap();
        assert_eq!(s.resolve(10, 10), (100, 50));
        assert_eq!(parse_size("10").unwrap().resolve(1, 1), (10, 10));
        assert_eq!(parse_size("50%").unwrap().resolve(200, 100), (100, 50));
        assert_eq!(parse_size("x20").unwrap().resolve(1, 1), (20, 20));
        assert!(parse_size("abc").is_err());
    }

    #[test]
    fn radius_sigma() {
        assert_eq!(parse_radius_sigma("0x3").unwrap(), (0.0, Some(3.0), vec![]));
        assert_eq!(parse_radius_sigma("5").unwrap(), (5.0, None, vec![]));
        assert_eq!(
            parse_radius_sigma("0x1+1.5+0.05").unwrap(),
            (0.0, Some(1.0), vec![1.5, 0.05])
        );
    }

    #[test]
    fn gravity_place() {
        assert_eq!(
            Gravity::NorthWest.place((100, 100), (10, 10), (5, 5)),
            (5, 5)
        );
        assert_eq!(
            Gravity::SouthEast.place((100, 100), (10, 10), (5, 5)),
            (85, 85)
        );
        assert_eq!(
            Gravity::Center.place((100, 100), (10, 10), (0, 0)),
            (45, 45)
        );
    }

    #[test]
    fn index_lists() {
        assert_eq!(parse_index_list("-1", 3).unwrap(), vec![2]);
        assert_eq!(parse_index_list("0,2", 3).unwrap(), vec![0, 2]);
        assert_eq!(parse_index_list("0-2", 3).unwrap(), vec![0, 1, 2]);
        assert_eq!(parse_index_list("-2--1", 3).unwrap(), vec![1, 2]);
        assert!(parse_index_list("5", 3).is_err());
    }
}
