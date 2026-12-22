/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Sizes and positions: how `resize` fits an image, and where gravity
//! places things.

use zune_imageprocs::resize::ResizeMethod;

use crate::color::Rgba;

/// How `resize` fits the image into the target size
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Fit {
    /// Cover both dimensions, cropping the overflow
    Cover,
    /// Fit inside both dimensions, padding the rest with the background
    Contain,
    /// Stretch to both dimensions, ignoring the aspect ratio
    Fill,
    /// The largest size with both dimensions at most the target
    Inside,
    /// The smallest size with both dimensions at least the target
    Outside,
    /// The target is in percent of the size (not in sharp)
    Percentage,
    /// The target width is the number of pixels in total (not in sharp)
    Area,
}

impl Fit {
    pub fn parse(name: &str) -> Result<Fit, String> {
        Ok(match name {
            "cover" => Fit::Cover,
            "contain" => Fit::Contain,
            "fill" => Fit::Fill,
            "inside" => Fit::Inside,
            "outside" => Fit::Outside,
            "percentage" => Fit::Percentage,
            "area" => Fit::Area,
            other => return Err(format!("Unsupported fit {other:?}")),
        })
    }
}

/// Where something is placed: the nine compass points
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Gravity {
    Centre,
    North,
    NorthEast,
    East,
    SouthEast,
    South,
    SouthWest,
    West,
    NorthWest,
}

impl Gravity {
    /// Offset of an `inner` sized thing in an `outer` sized space, per axis:
    /// 0 at the start, `outer - inner` at the end, half way for the centre.
    /// Negative when `inner` is larger.
    pub fn offset(self, outer: (i64, i64), inner: (i64, i64)) -> (i64, i64) {
        let (dx, dy) = (outer.0 - inner.0, outer.1 - inner.1);
        let x = match self {
            Gravity::West | Gravity::NorthWest | Gravity::SouthWest => 0,
            Gravity::East | Gravity::NorthEast | Gravity::SouthEast => dx,
            _ => dx.div_euclid(2),
        };
        let y = match self {
            Gravity::North | Gravity::NorthWest | Gravity::NorthEast => 0,
            Gravity::South | Gravity::SouthWest | Gravity::SouthEast => dy,
            _ => dy.div_euclid(2),
        };
        (x, y)
    }
}

/// How `extend` fills the new pixels
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum ExtendMode {
    Background,
    Copy,
}

impl ExtendMode {
    pub fn parse(name: &str) -> Result<ExtendMode, String> {
        Ok(match name {
            "background" => ExtendMode::Background,
            "copy" => ExtendMode::Copy,
            "repeat" | "mirror" => {
                return Err(format!(
                    "extendWith {name:?} is not supported; use background or copy"
                ))
            }
            other => return Err(format!("Unsupported extendWith {other:?}")),
        })
    }
}

/// A recorded `resize`
#[derive(Clone, Debug)]
pub struct ResizeSpec {
    pub width: Option<usize>,
    pub height: Option<usize>,
    pub fit: Fit,
    pub position: Gravity,
    pub background: Rgba,
    pub kernel: ResizeMethod,
    pub without_enlargement: bool,
    pub without_reduction: bool,
}

/// How the resized image meets the requested box
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Canvas {
    /// cover: scale to cover the box, then crop
    Crop,
    /// contain: scale to fit the box, then embed in it
    Embed,
    /// inside: scale to fit the box
    Max,
    /// outside: scale to cover the box
    Min,
    /// fill: scale each axis to the box
    IgnoreAspect,
}

impl Fit {
    pub fn canvas(self) -> Canvas {
        match self {
            Fit::Cover => Canvas::Crop,
            Fit::Contain => Canvas::Embed,
            Fit::Fill => Canvas::IgnoreAspect,
            Fit::Inside => Canvas::Max,
            Fit::Outside => Canvas::Min,
            Fit::Percentage | Fit::Area => Canvas::IgnoreAspect,
        }
    }
}

impl ResizeSpec {
    /// The horizontal and vertical shrink factors for an image of `width` x
    /// `height`
    pub fn shrink(&self, width: usize, height: usize) -> (f64, f64) {
        let (tw, th) = (self.width, self.height);
        let (w, h) = (width as f64, height as f64);
        match self.fit {
            Fit::Percentage => {
                let x = tw.or(th).map_or(1.0, |p| 100.0 / p as f64);
                let y = th.or(tw).map_or(1.0, |p| 100.0 / p as f64);
                return (x.min(w), y.min(h));
            }
            Fit::Area => {
                let s = tw.or(th).map_or(1.0, |area| (w * h / area as f64).sqrt());
                return (s.min(w), s.min(h));
            }
            _ => {}
        }
        let canvas = self.fit.canvas();
        let (mut hs, mut vs) = (1.0_f64, 1.0_f64);
        match (tw, th) {
            (Some(tw), Some(th)) => {
                hs = w / tw as f64;
                vs = h / th as f64;
                match canvas {
                    Canvas::Crop | Canvas::Min => {
                        let s = hs.min(vs);
                        hs = s;
                        vs = s;
                    }
                    Canvas::Embed | Canvas::Max => {
                        let s = hs.max(vs);
                        hs = s;
                        vs = s;
                    }
                    Canvas::IgnoreAspect => {}
                }
            }
            (Some(tw), None) => {
                hs = w / tw as f64;
                if canvas != Canvas::IgnoreAspect {
                    vs = hs;
                }
            }
            (None, Some(th)) => {
                vs = h / th as f64;
                if canvas != Canvas::IgnoreAspect {
                    hs = vs;
                }
            }
            (None, None) => {}
        }
        if self.without_reduction {
            hs = hs.min(1.0);
            vs = vs.min(1.0);
        } else if self.without_enlargement {
            hs = hs.max(1.0);
            vs = vs.max(1.0);
        }
        (hs.min(w), vs.min(h))
    }

    /// The size an image of `width` x `height` scales to
    pub fn scaled(&self, width: usize, height: usize) -> (usize, usize) {
        let (hs, vs) = self.shrink(width, height);
        let size = |n: usize, s: f64| ((n as f64 / s).round() as usize).max(1);
        (size(width, hs), size(height, vs))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(width: Option<usize>, height: Option<usize>, fit: Fit) -> ResizeSpec {
        ResizeSpec {
            width,
            height,
            fit,
            position: Gravity::Centre,
            background: Rgba::BLACK,
            kernel: ResizeMethod::Lanczos3,
            without_enlargement: false,
            without_reduction: false,
        }
    }

    #[test]
    fn fits() {
        // 400x300 into 200x200
        assert_eq!(
            spec(Some(200), Some(200), Fit::Cover).scaled(400, 300),
            (267, 200)
        );
        assert_eq!(
            spec(Some(200), Some(200), Fit::Contain).scaled(400, 300),
            (200, 150)
        );
        assert_eq!(
            spec(Some(200), Some(200), Fit::Fill).scaled(400, 300),
            (200, 200)
        );
        assert_eq!(
            spec(Some(200), Some(200), Fit::Inside).scaled(400, 300),
            (200, 150)
        );
        assert_eq!(
            spec(Some(200), Some(200), Fit::Outside).scaled(400, 300),
            (267, 200)
        );
        assert_eq!(
            spec(Some(100), None, Fit::Cover).scaled(400, 300),
            (100, 75)
        );
    }

    #[test]
    fn percentage_and_area() {
        assert_eq!(spec(Some(50), None, Fit::Percentage).scaled(640, 480), (320, 240));
        assert_eq!(spec(Some(50), Some(200), Fit::Percentage).scaled(64, 48), (32, 96));
        assert_eq!(spec(Some(4800), None, Fit::Area).scaled(640, 480), (80, 60));
    }

    #[test]
    fn without_enlargement() {
        let mut s = spec(Some(800), Some(800), Fit::Inside);
        s.without_enlargement = true;
        assert_eq!(s.scaled(400, 300), (400, 300));
        let mut s = spec(Some(100), Some(100), Fit::Cover);
        s.without_reduction = true;
        assert_eq!(s.scaled(400, 300), (400, 300));
    }

    #[test]
    fn gravity_offsets() {
        assert_eq!(Gravity::Centre.offset((10, 10), (4, 4)), (3, 3));
        assert_eq!(Gravity::SouthEast.offset((10, 10), (4, 4)), (6, 6));
        assert_eq!(Gravity::NorthWest.offset((10, 10), (4, 4)), (0, 0));
        assert_eq!(Gravity::East.offset((10, 10), (4, 4)), (6, 3));
    }
}
