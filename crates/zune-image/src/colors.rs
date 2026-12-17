//! Colors, see [`Image::background_color`](crate::image::Image::background_color)
use crate::image::MAX_CHANNELS;

/// A color, with each channel normalized to `0.0..=1.0`
#[derive(Clone, Debug, Copy, PartialEq)]
pub struct Color {
    colors: [f32; MAX_CHANNELS],
}

impl Color {
    /// Opaque black
    pub fn black() -> Self {
        Color {
            colors: [0.0, 0.0, 0.0, 1.0],
        }
    }
    /// Opaque white
    pub fn white() -> Self {
        Color {
            colors: [1.0, 1.0, 1.0, 1.0],
        }
    }
}
