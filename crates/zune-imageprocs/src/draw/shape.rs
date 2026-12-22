/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Shapes to draw, and SVG paths.

use core::f64::consts::{FRAC_PI_2, PI, TAU};

use tiny_skia::{Path, PathBuilder, PathSegment};
use zune_image::errors::ImageErrors;

use super::round_rect;
use crate::prelude::*;

/// `x` and `y`
pub type Point = (f64, f64);

/// A shape for [`Draw`](super::Draw)
///
/// Coordinates are the centers of pixels, as in ImageMagick, see
/// [there](super#coordinates).
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum Shape {
    /// From one point to the other
    Line(Point, Point),
    /// Two opposite corners
    Rectangle(Point, Point),
    /// The top left corner, the bottom right one, and the horizontal and vertical radius
    /// of the corners
    RoundRectangle(Point, Point, Point),
    /// The center and the radius
    Circle(Point, f64),
    /// The center, and the horizontal and vertical radius
    Ellipse(Point, Point),
    /// Part of an ellipse: the center, the radii, and the angles in degrees it goes from
    /// and to, clockwise from the right. Filled, it is closed with a straight line.
    Arc(Point, Point, (f64, f64)),
    /// Lines from point to point
    Polyline(Vec<Point>),
    /// Lines from point to point, and back to the first
    Polygon(Vec<Point>),
    /// One Bezier curve, with all of the points as its control points
    Bezier(Vec<Point>),
    /// Any path. See [`svg_path`] for one from a string.
    Path(Path),
}

impl Shape {
    /// The shape as a path. `None` if there is nothing to draw.
    ///
    /// # Errors
    /// If a number is infinite or NaN, a radius is negative, an angle above 36000 degrees, or
    /// there are too few points
    pub fn to_path(&self) -> Result<Option<Path>, ImageErrors> {
        let finite = |points: &[Point]| points.iter().all(|p| p.0.is_finite() && p.1.is_finite());
        let valid = match self {
            Shape::Line(a, b) | Shape::Rectangle(a, b) | Shape::Ellipse(a, b) => finite(&[*a, *b]),
            Shape::RoundRectangle(a, b, c) | Shape::Arc(a, b, c) => finite(&[*a, *b, *c]),
            Shape::Circle(a, r) => finite(&[*a, (*r, 0.0)]),
            Shape::Polyline(p) | Shape::Polygon(p) | Shape::Bezier(p) => finite(p),
            Shape::Path(_) => true,
        };
        if !valid {
            return Err("the coordinates of a shape have to be finite".into());
        }
        let mut path = PathBuilder::new();
        match self {
            Shape::Line(a, b) => polyline(&mut path, &[*a, *b]),
            Shape::Rectangle(a, b) => {
                polyline(&mut path, &[*a, (a.0, b.1), *b, (b.0, a.1)]);
                path.close();
            }
            Shape::RoundRectangle(a, b, r) => {
                let size = (b.0 - a.0, b.1 - a.1);
                if size.0 < 0.0 || size.1 < 0.0 || r.0 < 0.0 || r.1 < 0.0 {
                    return Err("a round rectangle needs its top left corner first, and a radius that is not negative".into());
                }
                let [x, y, w, h, rx, ry] = [a.0, a.1, size.0, size.1, r.0, r.1].map(|v| v as f32);
                return Ok(round_rect(x, y, w, h, rx, ry));
            }
            Shape::Circle(center, radius) => {
                return Shape::Ellipse(*center, (*radius, *radius)).to_path()
            }
            Shape::Ellipse(center, radii) => {
                return Shape::Arc(*center, *radii, (0.0, 360.0)).to_path()
            }
            Shape::Arc(center, radii, (start, end)) => {
                if radii.0 < 0.0 || radii.1 < 0.0 {
                    return Err("an ellipse needs radii that are not negative".into());
                }
                // every turn is drawn, so billions of them would take forever
                if start.abs().max(end.abs()) > 36_000.0 {
                    return Err(format!("the angles {start},{end} are too large").into());
                }
                ellipse(&mut path, *center, *radii, *start, *end);
            }
            Shape::Polyline(points) => polyline(&mut path, points),
            Shape::Polygon(points) => {
                polyline(&mut path, points);
                path.close();
            }
            Shape::Bezier(points) => {
                if points.len() < 3 {
                    return Err("a Bezier curve needs at least 3 points".into());
                }
                bezier(&mut path, points);
            }
            Shape::Path(path) => return Ok(Some(path.clone())),
        }
        Ok(path.finish())
    }
}

fn polyline(path: &mut PathBuilder, points: &[Point]) {
    for (i, p) in points.iter().enumerate() {
        if i == 0 {
            path.move_to(p.0 as f32, p.1 as f32);
        } else {
            path.line_to(p.0 as f32, p.1 as f32);
        }
    }
}

/// Add an arc of an ellipse, angles in radians. With `connect` a line goes from the end
/// of the path to the start of the arc, otherwise the arc starts a new contour.
fn arc(path: &mut PathBuilder, c: Point, r: Point, start: f64, end: f64, connect: bool) {
    rotated_arc(path, c, r, 0.0, start, end, connect);
}

fn rotated_arc(
    path: &mut PathBuilder, c: Point, r: Point, rotation: f64, start: f64, end: f64, connect: bool,
) {
    let (sin, cos) = rotation.sin_cos();
    let map = |x: f64, y: f64| {
        let (x, y) = (x * r.0, y * r.1);
        ((c.0 + x * cos - y * sin) as f32, (c.1 + x * sin + y * cos) as f32)
    };
    let pieces = ((end - start).abs() / FRAC_PI_2 - 1e-9).ceil().max(1.0);
    let step = (end - start) / pieces;
    // distance of the control points along the tangents
    let k = 4.0 / 3.0 * (step / 4.0).tan();

    let (s, c) = start.sin_cos();
    let (x, y) = map(c, s);
    if connect {
        path.line_to(x, y);
    } else {
        path.move_to(x, y);
    }
    for i in 0..pieces as usize {
        let (s0, c0) = (start + step * i as f64).sin_cos();
        let (s1, c1) = (start + step * (i + 1) as f64).sin_cos();
        let (p1, p2, p3) =
            (map(c0 - k * s0, s0 + k * c0), map(c1 + k * s1, s1 - k * c1), map(c1, s1));
        path.cubic_to(p1.0, p1.1, p2.0, p2.1, p3.0, p3.1);
    }
}

/// An ellipse from `start` to `end` degrees, clockwise. All of it is a closed contour.
fn ellipse(path: &mut PathBuilder, c: Point, r: Point, start: f64, end: f64) {
    if r.0 < 1e-9 || r.1 < 1e-9 {
        return;
    }
    // an end before the start is a turn (or more) later
    let end = if end < start { end + 360.0 * ((start - end) / 360.0).ceil() } else { end };
    let whole = ((end - start) % 360.0).abs() < 1e-9 && end > start;
    let end = if whole { start + 360.0 } else { end };
    arc(path, c, r, start.to_radians(), end.to_radians(), false);
    if whole {
        path.close();
    }
}

/// One Bezier curve with all of `points` as its control points
fn bezier(path: &mut PathBuilder, points: &[Point]) {
    let f = |p: Point| (p.0 as f32, p.1 as f32);
    let start = f(points[0]);
    path.move_to(start.0, start.1);
    match *points {
        [_, b, c] => {
            let (b, c) = (f(b), f(c));
            path.quad_to(b.0, b.1, c.0, c.1);
        }
        [_, b, c, d] => {
            let (b, c, d) = (f(b), f(c), f(d));
            path.cubic_to(b.0, b.1, c.0, c.1, d.0, d.1);
        }
        _ => {
            const STEPS: usize = 200;
            let mut work = points.to_vec();
            for step in 1..=STEPS {
                let t = step as f64 / STEPS as f64;
                work.copy_from_slice(points);
                // de Casteljau
                for n in (1..work.len()).rev() {
                    for i in 0..n {
                        let (a, b) = (work[i], work[i + 1]);
                        work[i] = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                    }
                }
                let p = f(work[0]);
                path.line_to(p.0, p.1);
            }
        }
    }
}

/// tiny-skia can panic or take forever with coordinates above this
pub(super) const LIMIT: f32 = 1e6;

/// Whether tiny-skia can take the coordinates of `path`. It checks for NaN itself, but not
/// the first two points.
pub(super) fn is_limited(path: &Path) -> bool {
    path.points().iter().all(|p| p.x.abs() <= LIMIT && p.y.abs() <= LIMIT)
}

/// `path` with coordinates limited to what tiny-skia can take, `None` if some are NaN
pub(super) fn limited(path: Path) -> Option<Path> {
    if is_limited(&path) {
        return Some(path);
    }
    if path.points().iter().any(|p| p.x.is_nan() || p.y.is_nan()) {
        return None;
    }
    rebuild(&path, false, |v| v.clamp(-LIMIT, LIMIT))
}

/// `path` with every contour closed, which is how it is filled
pub(super) fn closed(path: &Path) -> Option<Path> {
    rebuild(path, true, |v| v)
}

fn rebuild(path: &Path, close: bool, map: impl Fn(f32) -> f32) -> Option<Path> {
    let mut out = PathBuilder::new();
    let f = |p: tiny_skia::Point| (map(p.x), map(p.y));
    for segment in path.segments() {
        match segment {
            PathSegment::MoveTo(p) => {
                if close && !out.is_empty() {
                    out.close();
                }
                let p = f(p);
                out.move_to(p.0, p.1);
            }
            PathSegment::LineTo(p) => {
                let p = f(p);
                out.line_to(p.0, p.1);
            }
            PathSegment::QuadTo(a, p) => {
                let (a, p) = (f(a), f(p));
                out.quad_to(a.0, a.1, p.0, p.1);
            }
            PathSegment::CubicTo(a, b, p) => {
                let (a, b, p) = (f(a), f(b), f(p));
                out.cubic_to(a.0, a.1, b.0, b.1, p.0, p.1);
            }
            PathSegment::Close => out.close(),
        }
    }
    if close {
        out.close();
    }
    out.finish()
}

/// Reads numbers and flags of a path string
struct Reader<'a> {
    rest: &'a str,
}

impl Reader<'_> {
    fn skip(&mut self) {
        self.rest = self.rest.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
    }

    fn number(&mut self) -> Option<f64> {
        self.skip();
        let len = number_length(self.rest)?;
        let value = self.rest[..len].parse().ok().filter(|v: &f64| v.is_finite())?;
        self.rest = &self.rest[len..];
        Some(value)
    }

    /// `0` or `1`, which needs no space after it
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let flag = match self.rest.as_bytes().first()? {
            b'0' => false,
            b'1' => true,
            _ => return None,
        };
        self.rest = &self.rest[1..];
        Some(flag)
    }
}

/// Bytes of the number `s` starts with
pub(super) fn number_length(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let digits = |from: usize| bytes[from..].iter().take_while(|b| b.is_ascii_digit()).count();
    let mut at = usize::from(matches!(bytes.first(), Some(b'+' | b'-')));
    let whole = digits(at);
    at += whole;
    let mut fraction = 0;
    if bytes.get(at) == Some(&b'.') {
        fraction = digits(at + 1);
        if whole + fraction > 0 {
            at += 1 + fraction;
        }
    }
    if whole + fraction == 0 {
        return None;
    }
    if matches!(bytes.get(at), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(bytes.get(at + 1), Some(b'+' | b'-')));
        let exponent = digits(at + 1 + sign);
        if exponent > 0 {
            at += 1 + sign + exponent;
        }
    }
    Some(at)
}

/// Parse an SVG path, such as `M 10,10 L 50,50 Z`. `None` is a path with nothing in it.
///
/// # Errors
/// If it is not a valid path
pub fn svg_path(source: &str) -> Result<Option<Path>, ImageErrors> {
    let error = |r: &Reader| {
        let near: String = r.rest.chars().take(20).collect();
        ImageErrors::GenericString(format!("invalid path near `{near}`"))
    };
    let mut r = Reader { rest: source };
    let mut path = PathBuilder::new();
    let (mut at, mut start): (Point, Point) = ((0.0, 0.0), (0.0, 0.0));
    // control point of the previous curve, which S and T continue from
    let (mut cubic, mut quad): (Option<Point>, Option<Point>) = (None, None);
    let mut command = None;
    let mut open = false;

    loop {
        r.skip();
        let Some(c) = r.rest.chars().next() else { break };
        if c.is_ascii_alphabetic() {
            r.rest = &r.rest[1..];
            command = Some(c);
        } else if command.is_none_or(|c| c == 'z' || c == 'Z') || number_length(r.rest).is_none() {
            return Err(error(&r));
        }
        let c = command.ok_or_else(|| error(&r))?;
        let (dx, dy) = if c.is_ascii_lowercase() { at } else { (0.0, 0.0) };
        macro_rules! x {
            () => {
                r.number().ok_or_else(|| error(&r))? + dx
            };
        }
        macro_rules! y {
            () => {
                r.number().ok_or_else(|| error(&r))? + dy
            };
        }
        macro_rules! point {
            () => {
                (x!(), y!())
            };
        }
        let upper = c.to_ascii_uppercase();
        // drawing goes on from a closed contour's start
        if !open && !matches!(upper, 'M' | 'Z') {
            path.move_to(at.0 as f32, at.1 as f32);
            open = true;
        }
        let (mut next_cubic, mut next_quad) = (None, None);
        match upper {
            'M' => {
                at = point!();
                start = at;
                path.move_to(at.0 as f32, at.1 as f32);
                open = true;
                // more points are lines
                command = Some(if c == 'm' { 'l' } else { 'L' });
            }
            'L' | 'H' | 'V' => {
                at = match upper {
                    'L' => point!(),
                    'H' => (x!(), at.1),
                    _ => (at.0, y!()),
                };
                path.line_to(at.0 as f32, at.1 as f32);
            }
            'C' | 'S' => {
                let a = if upper == 'C' { point!() } else { reflect(cubic, at) };
                let b = point!();
                at = point!();
                path.cubic_to(
                    a.0 as f32,
                    a.1 as f32,
                    b.0 as f32,
                    b.1 as f32,
                    at.0 as f32,
                    at.1 as f32,
                );
                next_cubic = Some(b);
            }
            'Q' | 'T' => {
                let a = if upper == 'Q' { point!() } else { reflect(quad, at) };
                at = point!();
                path.quad_to(a.0 as f32, a.1 as f32, at.0 as f32, at.1 as f32);
                next_quad = Some(a);
            }
            'A' => {
                let mut number = || r.number().ok_or_else(|| error(&r));
                let (rx, ry, angle) = (number()?, number()?, number()?);
                let large = r.flag().ok_or_else(|| error(&r))?;
                let sweep = r.flag().ok_or_else(|| error(&r))?;
                let end = point!();
                svg_arc(&mut path, at, (rx.abs(), ry.abs()), angle.to_radians(), large, sweep, end);
                at = end;
            }
            'Z' => {
                if open {
                    path.close();
                }
                open = false;
                at = start;
            }
            _ => return Err(format!("unknown path command `{c}`").into()),
        }
        (cubic, quad) = (next_cubic, next_quad);
    }
    Ok(path.finish())
}

/// The control point mirrored at the current point, or the current point without one
fn reflect(control: Option<Point>, at: Point) -> Point {
    control.map_or(at, |c| (2.0 * at.0 - c.0, 2.0 * at.1 - c.1))
}

/// An SVG arc, given by its ends (SVG 1.1 appendix F.6)
fn svg_arc(
    path: &mut PathBuilder, from: Point, r: Point, rotation: f64, large: bool, sweep: bool,
    to: Point,
) {
    if from == to {
        return;
    }
    if r.0 < 1e-9 || r.1 < 1e-9 {
        path.line_to(to.0 as f32, to.1 as f32);
        return;
    }
    let (sin, cos) = rotation.sin_cos();
    let (hx, hy) = ((from.0 - to.0) / 2.0, (from.1 - to.1) / 2.0);
    let (x, y) = (cos * hx + sin * hy, cos * hy - sin * hx);
    // radii that are too small are scaled up
    let need = ((x / r.0).powi(2) + (y / r.1).powi(2)).sqrt().max(1.0);
    let (rx, ry) = (r.0 * need, r.1 * need);
    let d = (rx * y).powi(2) + (ry * x).powi(2);
    let mut k = (((rx * ry).powi(2) - d).max(0.0) / d).sqrt();
    if large == sweep {
        k = -k;
    }
    let (cx, cy) = (k * rx * y / ry, -k * ry * x / rx);
    let center =
        (cos * cx - sin * cy + (from.0 + to.0) / 2.0, sin * cx + cos * cy + (from.1 + to.1) / 2.0);
    let start = ((y - cy) / ry).atan2((x - cx) / rx);
    let mut turn = ((-y - cy) / ry).atan2((-x - cx) / rx) - start;
    if sweep && turn < 0.0 {
        turn += TAU;
    } else if !sweep && turn > 0.0 {
        turn -= TAU;
    }
    debug_assert!(turn.abs() <= 2.0 * PI + 1e-6);
    rotated_arc(path, center, (rx, ry), rotation, start, start + turn, true);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bounds(source: &str) -> [i32; 4] {
        let b = svg_path(source).unwrap().unwrap().compute_tight_bounds().unwrap();
        [b.left(), b.top(), b.right(), b.bottom()].map(|v| v.round() as i32)
    }

    #[test]
    fn numbers() {
        for (s, len) in [("10-5", 2), ("-.5.5", 3), ("1e3x", 3), ("1e", 1), ("5.", 2), ("+7,", 2)] {
            assert_eq!(number_length(s), Some(len), "{s}");
        }
        for s in ["", "-", ".", "x1", "e5"] {
            assert_eq!(number_length(s), None, "{s}");
        }
    }

    #[test]
    fn svg_paths() {
        assert_eq!(bounds("M10,10 L50,60 Z"), [10, 10, 50, 60]);
        assert_eq!(bounds("m10 10 20 0 0 30z m5 5 h50"), [10, 10, 65, 40]);
        assert_eq!(bounds("M10,10H50V60h-60"), [-10, 10, 50, 60]);
        // half circles: above, and below
        assert_eq!(bounds("M0,50 A50,50 0 0 1 100,50"), [0, 0, 100, 50]);
        assert_eq!(bounds("M0,50a50,50 0 00100,0"), [0, 50, 100, 100]);
        // S and T mirror the control point
        assert_eq!(bounds("M0,0 C0,40 40,40 40,0 S80,-40 80,0"), [0, -30, 80, 30]);
        assert_eq!(bounds("M0,0 Q20,40 40,0 T80,0"), [0, -20, 80, 20]);
    }

    #[test]
    fn bad_paths_are_errors() {
        for s in ["10,10", "M10", "M1,1 X5", "M1,1 L5", "M0,0 A5,5 0 2 1 9,9", "M0,0 Z 5,5", "M1,é"]
        {
            assert!(svg_path(s).is_err(), "{s}");
        }
        assert!(svg_path("").unwrap().is_none());
    }

    #[test]
    fn ellipse_angles() {
        let tight = |start, end| {
            let mut path = PathBuilder::new();
            ellipse(&mut path, (0.0, 0.0), (10.0, 10.0), start, end);
            let b = path.finish().unwrap().compute_tight_bounds().unwrap();
            [b.left(), b.top(), b.right(), b.bottom()].map(|v| v.round() as i32)
        };
        assert_eq!(tight(0.0, 360.0), [-10, -10, 10, 10]);
        assert_eq!(tight(0.0, 180.0), [-10, 0, 10, 10]);
        assert_eq!(tight(270.0, 90.0), [0, -10, 10, 10]);
    }

    #[test]
    fn bezier_of_any_degree() {
        let mut path = PathBuilder::new();
        bezier(&mut path, &[(0.0, 0.0), (0.0, 32.0), (20.0, 32.0), (40.0, 32.0), (40.0, 0.0)]);
        let b = path.finish().unwrap().bounds();
        assert_eq!((b.left(), b.right(), b.bottom()), (0.0, 40.0, 28.0));
    }
}
