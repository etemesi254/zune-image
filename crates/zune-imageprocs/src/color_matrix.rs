//! Perform a color matrix operation
//!
//! A color matrix is a type of operation where the colors of an RGBA image are multiplied by
//! an arbitrary 4*5 matrix.
//!
//! The matrix is equivalent to the operation
//! ```text
//! red   = m[0][0]*r + m[0][1]*g + m[0][2]*b + m[0][3]*a + m[0][4]
//! green = m[1][0]*r + m[1][1]*g + m[1][2]*b + m[1][3]*a + m[1][4]
//! blue  = m[2][0]*r + m[2][1]*g + m[2][2]*b + m[2][3]*a + m[2][4]
//! alpha = m[3][0]*r + m[3][1]*g + m[3][2]*b + m[3][3]*a + m[3][4]
//!```
//! This is most similar to Android's [ColorMatrix](https://developer.android.com/reference/android/graphics/ColorMatrix) operation
//!  with the difference being that matrix values are always between 0 and 1 and the library will do appropriate scaling
//!
//! This is similar to imagemagick's [color-matrix](https://imagemagick.org/script/command-line-options.php?#color-matrix) operator
//! with some examples provided in the website at [Color matrix operator](https://imagemagick.org/Usage/color_mods/#color-matrix)
//!
//!
//! A playground to build color matrices can be found [here](https://fecolormatrix.com/) (external link, not affiliated)
//!
//!
//! ## Examples of color matrix
//!
//! - An identity color matrix that does nothing
//! ```text
//! [[1.0,0.0,0.0,0.0,0.0],
//!  [0.0,1.0,0.0,0.0,0.0]
//!  [0.0,0.0,1.0,0.0,0.0]
//!  [0.0,0.0,0.0,1.0,0.0]]
//! ```
//! - A matrix that converts an RGB image to grayscale in the ratio .2,.5,.3
//!
//! ```text
//![[0.2, 0.5, 0.3, 0.0, 0.0],
//! [0.2, 0.5, 0.3, 0.0, 0.0],
//! [0.2, 0.5, 0.3, 0.0, 0.0],
//! [0.0, 0.0, 0.0, 1.0, 0.0]]
//! ```
//!
//!  - A Matrix that inverts it's color
//!
//! ```text
//! [[-1.0,  0.0, 0.0, 0.0, 1.0],
//!   [0.0, -1.0, 0.0, 0.0, 1.0],
//!   [0.0, 0.0, -0.1, 0.0, 1.0],
//!   [0.0, 0.0,  0.0, 1.0, 1.0]]
//! ```
#![allow(dead_code)]

#[cfg(not(feature = "std"))]
#[allow(unused_imports)] // the tests link std, whose methods take over
use num_traits::Float;
use zune_core::bit_depth::BitType;
use zune_core::colorspace::ColorSpace;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::{OperationColorValues, OperationsTrait};

use crate::traits::NumOps;

/// Applies a 4x5 color matrix transformation to the image.
///
/// A color matrix operation multiplies the RGBA color channels of an image by an
/// arbitrary transformation matrix. This is incredibly powerful for applying color
/// grading, sepia filters, hue shifts, saturation adjustments, and color inversions.
///
/// Internally, the image is converted to `ColorSpace::RGBA`, processed, and then
/// safely converted back to its original colorspace.
///
/// # Mathematical Definition
///
/// For a given pixel with channels `(R, G, B, A)`, the new values are computed as:
///
/// ```text
/// R' = (m[0][0] * R) + (m[0][1] * G) + (m[0][2] * B) + (m[0][3] * A) + (m[0][4] * MAX)
/// G' = (m[1][0] * R) + (m[1][1] * G) + (m[1][2] * B) + (m[1][3] * A) + (m[1][4] * MAX)
/// B' = (m[2][0] * R) + (m[2][1] * G) + (m[2][2] * B) + (m[2][3] * A) + (m[2][4] * MAX)
/// A' = (m[3][0] * R) + (m[3][1] * G) + (m[3][2] * B) + (m[3][3] * A) + (m[3][4] * MAX)
/// ```
///
/// *Note:* The final column (`m[x][4]`) represents a translation (offset). It is expected
/// to be a normalized value between `0.0` and `1.0`, which the library scales appropriately
/// by the maximum value of the bit depth (`MAX`).
///
/// # Examples
///
/// **Identity Matrix** (Does nothing):
/// ```text
/// [[1.0, 0.0, 0.0, 0.0, 0.0],
///  [0.0, 1.0, 0.0, 0.0, 0.0],
///  [0.0, 0.0, 1.0, 0.0, 0.0],
///  [0.0, 0.0, 0.0, 1.0, 0.0]]
/// ```
///
/// **Grayscale Conversion** (Luminance weights):
/// ```text
/// [[0.2, 0.5, 0.3, 0.0, 0.0],
///  [0.2, 0.5, 0.3, 0.0, 0.0],
///  [0.2, 0.5, 0.3, 0.0, 0.0],
///  [0.0, 0.0, 0.0, 1.0, 0.0]]
/// ```
///
/// **Color Invert**:
/// ```text
/// [[-1.0,  0.0,  0.0, 0.0, 1.0],
///  [ 0.0, -1.0,  0.0, 0.0, 1.0],
///  [ 0.0,  0.0, -1.0, 0.0, 1.0],
///  [ 0.0,  0.0,  0.0, 1.0, 0.0]]
/// ```
pub struct ColorMatrix {
    matrix: [[f32; 5]; 4],
}

impl ColorMatrix {
    /// Create a new color matrix
    ///
    /// This will also convert the image to RGBA, process it in that colorspace and then convert
    /// it to the original colorspace, so there is no
    #[must_use]
    pub fn new(matrix: [[f32; 5]; 4]) -> ColorMatrix {
        ColorMatrix { matrix }
    }
    /// Try to create a new color matrix from a slice
    /// of data, the length of the slice must be 20 otherwise
    /// this function will return None
    #[must_use]
    pub fn try_from_slice(slice: &[f32]) -> Option<ColorMatrix> {
        if slice.len() == 20 {
            let mut matrix = [[0f32; 5]; 4];
            let mut c = slice.chunks_exact(5);
            for x in &mut matrix {
                x.copy_from_slice(c.next().unwrap());
            }
            Some(ColorMatrix::new(matrix))
        } else {
            None
        }
    }

    /// Create a color matrix from an RGB-only matrix, leaving alpha untouched.
    ///
    /// `rgb` is a row-major 3x3 matrix and `offset` the per-channel translation
    /// (normalized, `0.0` to `1.0`).
    #[must_use]
    pub fn from_rgb(rgb: [[f32; 3]; 3], offset: [f32; 3]) -> ColorMatrix {
        let mut matrix = [[0f32; 5]; 4];
        for (row, (rgb_row, off)) in matrix.iter_mut().zip(rgb.iter().zip(offset)) {
            row[..3].copy_from_slice(rgb_row);
            row[4] = off;
        }
        matrix[3][3] = 1.0;
        ColorMatrix::new(matrix)
    }

    /// The identity matrix, which leaves the image unchanged.
    #[must_use]
    pub fn identity() -> ColorMatrix {
        ColorMatrix::from_rgb([[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]], [0.; 3])
    }

    /// Invert the color channels, leaving alpha untouched.
    #[must_use]
    pub fn invert() -> ColorMatrix {
        ColorMatrix::from_rgb([[-1., 0., 0.], [0., -1., 0.], [0., 0., -1.]], [1.; 3])
    }

    /// Convert to grayscale using Rec. 709 luminance weights.
    ///
    /// `amount` is the strength of the effect, `0.0` leaves the image unchanged
    /// and `1.0` is fully grayscale. This matches the CSS `grayscale()` filter.
    #[must_use]
    pub fn grayscale(amount: f32) -> ColorMatrix {
        let a = 1.0 - amount.clamp(0.0, 1.0);
        ColorMatrix::from_rgb(
            [
                [
                    0.2126 + 0.7874 * a,
                    0.7152 - 0.7152 * a,
                    0.0722 - 0.0722 * a,
                ],
                [
                    0.2126 - 0.2126 * a,
                    0.7152 + 0.2848 * a,
                    0.0722 - 0.0722 * a,
                ],
                [
                    0.2126 - 0.2126 * a,
                    0.7152 - 0.7152 * a,
                    0.0722 + 0.9278 * a,
                ],
            ],
            [0.; 3],
        )
    }

    /// Apply a sepia tone.
    ///
    /// `amount` is the strength of the effect, `0.0` leaves the image unchanged
    /// and `1.0` is full sepia. This matches the CSS `sepia()` filter.
    #[must_use]
    pub fn sepia(amount: f32) -> ColorMatrix {
        let a = 1.0 - amount.clamp(0.0, 1.0);
        ColorMatrix::from_rgb(
            [
                [0.393 + 0.607 * a, 0.769 - 0.769 * a, 0.189 - 0.189 * a],
                [0.349 - 0.349 * a, 0.686 + 0.314 * a, 0.168 - 0.168 * a],
                [0.272 - 0.272 * a, 0.534 - 0.534 * a, 0.131 + 0.869 * a],
            ],
            [0.; 3],
        )
    }

    /// Adjust saturation.
    ///
    /// `0.0` is fully desaturated, `1.0` leaves the image unchanged and values above
    /// `1.0` increase saturation. This matches the CSS `saturate()` filter.
    #[must_use]
    pub fn saturate(s: f32) -> ColorMatrix {
        ColorMatrix::from_rgb(
            [
                [0.213 + 0.787 * s, 0.715 - 0.715 * s, 0.072 - 0.072 * s],
                [0.213 - 0.213 * s, 0.715 + 0.285 * s, 0.072 - 0.072 * s],
                [0.213 - 0.213 * s, 0.715 - 0.715 * s, 0.072 + 0.928 * s],
            ],
            [0.; 3],
        )
    }

    /// Rotate hues by `degrees`. This matches the CSS `hue-rotate()` filter.
    #[must_use]
    pub fn hue_rotate(degrees: f32) -> ColorMatrix {
        let (sin, cos) = degrees.to_radians().sin_cos();
        ColorMatrix::from_rgb(
            [
                [
                    0.213 + cos * 0.787 - sin * 0.213,
                    0.715 - cos * 0.715 - sin * 0.715,
                    0.072 - cos * 0.072 + sin * 0.928,
                ],
                [
                    0.213 - cos * 0.213 + sin * 0.143,
                    0.715 + cos * 0.285 + sin * 0.140,
                    0.072 - cos * 0.072 - sin * 0.283,
                ],
                [
                    0.213 - cos * 0.213 - sin * 0.787,
                    0.715 - cos * 0.715 + sin * 0.715,
                    0.072 + cos * 0.928 + sin * 0.072,
                ],
            ],
            [0.; 3],
        )
    }

    /// Return the underlying 4x5 matrix
    #[must_use]
    pub const fn matrix(&self) -> &[[f32; 5]; 4] {
        &self.matrix
    }
}

impl OperationsTrait for ColorMatrix {
    fn channel_mask_support(&self) -> zune_image::traits::ChannelMaskSupport {
        // each output channel mixes every input channel
        zune_image::traits::ChannelMaskSupport::Emulated
    }

    fn name(&self) -> &'static str {
        "Color Matrix"
    }

    fn operation_color_values(&self) -> OperationColorValues {
        OperationColorValues::Gamma
    }
    #[allow(clippy::many_single_char_names)]
    fn execute_impl(&self, image: &mut Image) -> Result<(), ImageErrors> {
        let original_color = image.colorspace();

        // convert to RGBA
        image.convert_color(ColorSpace::RGBA)?;

        let depth = image.depth();
        match depth.bit_type() {
            BitType::U8 => image.par_process_regions::<u8, _>(false, |region| {
                if let [r_slice, g_slice, b_slice, a_slice, ..] = region.channels {
                    color_matrix_component(r_slice, g_slice, b_slice, a_slice, &self.matrix);
                }
            })?,
            BitType::U16 => image.par_process_regions::<u16, _>(false, |region| {
                if let [r_slice, g_slice, b_slice, a_slice, ..] = region.channels {
                    color_matrix_component(r_slice, g_slice, b_slice, a_slice, &self.matrix);
                }
            })?,
            BitType::F32 => image.par_process_regions::<f32, _>(false, |region| {
                if let [r_slice, g_slice, b_slice, a_slice, ..] = region.channels {
                    color_matrix_component(r_slice, g_slice, b_slice, a_slice, &self.matrix);
                }
            })?,
            _ => {
                return Err(ImageErrors::ImageOperationNotImplemented(
                    self.name(),
                    depth.bit_type(),
                ))
            }
        }
        // convert back to original color
        image.convert_color(original_color)?;

        Ok(())
    }

    fn supported_types(&self) -> &'static [BitType] {
        &[BitType::U8, BitType::U16, BitType::F32]
    }
}

fn color_matrix_component<T: NumOps<T> + Copy>(
    c1: &mut [T], c2: &mut [T], c3: &mut [T], alpha: &mut [T], color_matrix: &[[f32; 5]; 4],
) where
    f32: From<T>,
{
    assert_eq!(c1.len(), c2.len());
    assert_eq!(c2.len(), c3.len());
    assert_eq!(c3.len(), alpha.len());

    let max_t = f32::from(T::MAX_VAL);
    // we need to multiply the first channel with the color matrix and then add the new offset only from the first row

    for (((r, g), b), a) in c1
        .iter_mut()
        .zip(c2.iter_mut())
        .zip(c3.iter_mut())
        .zip(alpha.iter_mut())
    {
        let r_f32 = f32::from(*r);
        let g_f32 = f32::from(*g);
        let b_f32 = f32::from(*b);
        let a_f32 = f32::from(*a);

        let r_matrix = color_matrix[0];
        let g_matrix = color_matrix[1];
        let b_matrix = color_matrix[2];
        let a_matrix = color_matrix[3];

        let new_r = (r_f32 * r_matrix[0])
            + (g_f32 * r_matrix[1])
            + (b_f32 * r_matrix[2])
            + (a_f32 * r_matrix[3])
            + (max_t * r_matrix[4]);

        let new_g = (r_f32 * g_matrix[0])
            + (g_f32 * g_matrix[1])
            + (b_f32 * g_matrix[2])
            + (a_f32 * g_matrix[3])
            + (max_t * g_matrix[4]);

        let new_b = (r_f32 * b_matrix[0])
            + (g_f32 * b_matrix[1])
            + (b_f32 * b_matrix[2])
            + (a_f32 * b_matrix[3])
            + (max_t * b_matrix[4]);

        let new_a = (r_f32 * a_matrix[0])
            + (g_f32 * a_matrix[1])
            + (b_f32 * a_matrix[2])
            + (a_f32 * a_matrix[3])
            + (max_t * a_matrix[4]);

        *r = T::from_f32(new_r);
        *g = T::from_f32(new_g);
        *b = T::from_f32(new_b);
        *a = T::from_f32(new_a);
    }
}

#[cfg(feature = "benchmarks")]
#[cfg(test)]
mod benchmarks {
    extern crate test;

    use zune_core::colorspace::ColorSpace;
    use zune_image::image::Image;
    use zune_image::traits::OperationsTrait;

    use crate::color_matrix::ColorMatrix;

    #[bench]
    fn bench_color_matrix_on_rgb_image(b: &mut test::Bencher) {
        let width = 800;
        let height = 800;
        let mut image = Image::fill(0.5f32, ColorSpace::RGB, width, height);
        let filter = ColorMatrix::new([
            [0.2, 0.5, 0.3, 0.0, 0.0],
            [0.2, 0.5, 0.3, 0.0, 0.0],
            [0.2, 0.5, 0.3, 0.0, 0.0],
            [0.0, 0.0, 0.0, 1.0, 0.0],
        ]);

        b.iter(|| {
            filter.execute(&mut image).unwrap();
        });
    }
}

#[cfg(test)]
mod tests {
    use crate::color_matrix::ColorMatrix;

    fn approx_eq(a: &ColorMatrix, b: &ColorMatrix) -> bool {
        a.matrix()
            .iter()
            .flatten()
            .zip(b.matrix().iter().flatten())
            .all(|(x, y)| (x - y).abs() < 1e-3)
    }

    #[test]
    fn presets_at_neutral_are_identity() {
        let id = ColorMatrix::identity();
        assert!(approx_eq(&ColorMatrix::grayscale(0.0), &id));
        assert!(approx_eq(&ColorMatrix::sepia(0.0), &id));
        assert!(approx_eq(&ColorMatrix::saturate(1.0), &id));
        assert!(approx_eq(&ColorMatrix::hue_rotate(0.0), &id));
        assert!(approx_eq(&ColorMatrix::hue_rotate(360.0), &id));
    }

    #[test]
    fn presets_keep_alpha() {
        for m in [
            ColorMatrix::invert(),
            ColorMatrix::sepia(1.0),
            ColorMatrix::grayscale(1.0),
            ColorMatrix::hue_rotate(90.0),
        ] {
            assert_eq!(m.matrix()[3], [0.0, 0.0, 0.0, 1.0, 0.0]);
        }
    }
}
