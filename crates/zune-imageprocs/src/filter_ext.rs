//! Chainable, by-value image filters.
//!
//! [`FilterExt`] is implemented for [`Image`] and wraps the
//! operations in this crate so they can be chained:
//!
//! ```
//! use zune_core::colorspace::ColorSpace;
//! use zune_image::errors::ImageErrors;
//! use zune_image::image::Image;
//! use zune_imageprocs::FilterExt;
//!
//! let image = Image::fill(128_u8, ColorSpace::RGB, 64, 64)
//!     .brighten(0.1)?
//!     .contrast(20.0)?
//!     .box_blur(3)?;
//! # Ok::<(), ImageErrors>(())
//! ```
use crate::prelude::*;
use crate::affine::AffineTransform;
use crate::append::{Append, AppendDirection};
use crate::bilateral_filter::BilateralFilter;
use crate::blend::Blend;
use crate::brighten::Brighten;
use crate::composite::{Composite, CompositeMethod, Gravity};
use crate::contrast::Contrast;
use crate::flip::FlipDirection;
use crate::hald_clut::HaldClut;
use crate::pad::Pad;
use crate::smush::{Smush, SmushDirection};
use crate::transfer_curve::{ConversionType, TransferCurve, TransferFunction};
use crate::mirror::MirrorMode;
use crate::resize::{ResizeDimensions, ResizeMethod};
use crate::spatial_ops::SpatialOperations;
use crate::threshold::ThresholdMethod;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::metadata::AlphaState;
use zune_image::traits::OperationsTrait;

fn apply_op<O: OperationsTrait>(mut img: Image, op: O) -> Result<Image, ImageErrors> {
    op.execute(&mut img)?;
    Ok(img)
}

/// Run an operation on a stack of images, returning the one it leaves
fn apply_stack<O: OperationsTrait>(mut stack: Vec<Image>, op: O) -> Result<Image, ImageErrors> {
    op.execute_multiple(&mut stack)?;
    stack
        .pop()
        .ok_or(ImageErrors::GenericStr("The operation left no image"))
}

/// Extension trait providing ergonomic, chainable image filters.
///
/// Every method consumes and returns a single `Image` and delegates to an
/// `OperationsTrait` implementation from this crate.
///
/// Operations on more than one image take the others as arguments, and only borrow them:
///
/// - [`composite`](Self::composite), [`composite_gravity`](Self::composite_gravity) and
///   [`blend`](Self::blend) draw another image onto `self`.
/// - [`append`](Self::append) and [`smush`](Self::smush) join other images to `self`.
/// - [`hald_clut`](Self::hald_clut) recolors `self` with a lookup table image.
///
/// [`AverageSequence`](crate::average::AverageSequence) and [`Swap`](crate::swap::Swap)
/// treat every image the same, so they are not part of this API. Run them on a
/// `Vec<Image>` with `OperationsTrait::execute_multiple`. To compare two images, see
/// [`ssim`](crate::ssim::ssim()).
///
/// # Design intent
///
/// This trait exists purely for ergonomics. It provides a fluent, pipeline-style
/// API over the underlying operation system.
///
/// All methods:
/// - consume `self` (to enable chaining without clones)
/// - return `Result<Self, ImageErrors>` for safe propagation
///
/// # Example
/// ```rust
/// use zune_core::colorspace::ColorSpace;
/// use zune_image::image::Image;
/// use zune_imageprocs::FilterExt;
/// let img = Image::fill(128_u8,ColorSpace::RGB,100,100);
/// // now carry out multiple operations at once,
/// // this will
/// //  1. Multiply the image pixels by 0.2
/// //  2. Blur the image in a 5x5 window
/// let img = img
///     .exposure(0.2,0.0)?
///     .median_blur(2)?;
///
/// Ok::<(),zune_image::errors::ImageErrors>(())
/// ```
pub trait FilterExt: Sized {
    /// Applies an affine transformation (any combination of rotation, scale,
    /// shear and translation) to the image.
    ///
    /// Pixels are resampled with bilinear interpolation in linear light, and the
    /// output canvas grows to hold the whole transformed image. Areas outside
    /// the source are filled with zero (transparent black, if the image has alpha).
    ///
    /// # Arguments
    ///
    /// * `transform` - The transform to apply; see [`AffineTransform`] for the
    ///   constructors and how to compose them.
    ///
    /// # Returns
    ///
    /// Returns the transformed `Image`, or an error if:
    /// - the transform is not invertible (e.g. a scale of `0`).
    /// - the image bit depth is unsupported.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn affine_transform(self, transform: AffineTransform) -> Result<Self, ImageErrors>;
    /// Automatically orients the image based on its EXIF metadata.
    ///
    /// This reads the EXIF `Orientation` tag (if present) and applies the necessary
    /// rotations or flips to ensure the image appears correctly oriented. After processing,
    /// the internal EXIF orientation tag is reset to `1` (Normal) to prevent double-rotation.
    ///
    /// **Note:** This requires the `exif` feature to be enabled in your `Cargo.toml`;
    /// without it, this method is not available.
    ///
    /// # Arguments
    ///
    /// This method takes no additional arguments.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` that is correctly oriented, or an error if:
    /// - the image colorspace is unsupported by the underlying transform operations
    /// - the bit depth is unsupported
    /// - internal invariants fail during execution
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if any of the underlying rotation or flipping operations fail.
    #[cfg(feature = "exif")]
    fn auto_orient(self) -> Result<Self, ImageErrors>;
    /// Applies a bilateral filter to the image to reduce noise while preserving edges.
    ///
    /// # Arguments
    ///
    /// * `d` - Diameter of each pixel neighborhood used during filtering.
    ///   If non-positive, it is automatically computed from `sigma_space`.
    /// * `sigma_color` - Filter sigma in the color space. A larger value means farther colors
    ///   within the neighborhood will be mixed together, creating larger areas of semi-equal color.
    /// * `sigma_space` - Filter sigma in the coordinate space. A larger value means farther pixels
    ///   will influence each other, provided their colors are close enough.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the filter applied, or an error if:
    /// - the image bit depth is unsupported (currently only `U8` and `U16` are supported).
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn bilateral_filter(
        self, d: i32, sigma_color: f32, sigma_space: f32,
    ) -> Result<Self, ImageErrors>;
    /// Blends `source` over this image with a uniform opacity.
    ///
    /// Each sample becomes `source * src_alpha + self * (1 - src_alpha)`, the
    /// same weight for every pixel and channel. To use per-pixel alpha instead,
    /// see [`composite`](Self::composite) with [`CompositeMethod::Over`].
    ///
    /// # Arguments
    ///
    /// * `source` - The image to blend in. Must have the same dimensions, depth and
    ///   colorspace as `self`. It is only borrowed, so it can be reused.
    /// * `src_alpha` - Opacity of `source`, from `0.0` (keep `self` unchanged) to
    ///   `1.0` (replace it with `source`).
    ///
    /// # Returns
    ///
    /// Returns the blended `Image`, or an error if:
    /// - the two images differ in dimensions, depth or colorspace.
    /// - `src_alpha` is NaN, infinite or subnormal.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn blend(self, source: &Self, src_alpha: f32) -> Result<Self, ImageErrors>;
    /// Applies a box blur to the image.
    ///
    /// A box blur averages the pixels within a given radius to create a smoothing effect.
    /// This implementation is highly optimized ($O(1)$ per pixel relative to radius),
    /// making it extremely fast even for very large blur radii.
    ///
    /// # Arguments
    ///
    /// * `radius` - The radius of the blur.
    ///   - A radius of `0` or `1` does nothing.
    ///   - Larger values produce a more pronounced blur.
    ///   - Even values are automatically bumped to the next odd value to maintain symmetry.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the blur applied, or an error if:
    /// - the image bit depth is unsupported (currently supports `U8`, `U16`, `F32`).
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn box_blur(self, radius: usize) -> Result<Self, ImageErrors>;
    /// Adjusts the brightness of the image.
    ///
    /// # Arguments
    ///
    /// * `by` - Brightness adjustment factor
    ///   - `0.0` → no change
    ///   - `1.0` → maximum brightness increase
    ///   - `-1.0` → maximum darkness (clamped)
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with brightness adjusted, or an error if:
    /// - the image colorspace is unsupported
    /// - the bit depth is unsupported
    /// - internal invariants fail during execution
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn brighten(self, by: f32) -> Result<Self, ImageErrors>;
    /// Applies a 4x5 color matrix transformation to the image.
    ///
    /// This converts the image to RGBA, multiplies each pixel's color values by the
    /// provided matrix, and converts the image back to its original colorspace.
    /// Matrix offset values (the 5th column) should be normalized between `0.0` and `1.0`.
    ///
    /// # Arguments
    ///
    /// * `matrix` - A `4x5` array of `f32` representing the transformation matrix.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the color transformation applied, or an error if:
    /// - the image bit depth is unsupported.
    /// - internal colorspace conversions fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn color_matrix(self, matrix: [[f32; 5]; 4]) -> Result<Self, ImageErrors>;
    /// Flips or rotates the image based on the provided direction.
    ///
    /// This operation performs geometric reflections or 180-degree rotations by safely
    /// reordering the underlying pixel data.
    ///
    /// # Arguments
    ///
    /// * `direction` - A `FlipDirection` specifying how the image should be transformed
    ///   (`Horizontal`, `Vertical`, or `Rotate180`).
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the flip applied, or an error if:
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn flip(self, direction: FlipDirection) -> Result<Self, ImageErrors>;
    /// Transforms the image's colors to match a target ICC color profile.
    ///
    /// This converts the image from its current embedded color profile to the specified
    /// target profile (e.g., sRGB, Display P3). If the image lacks an embedded ICC
    /// profile, it is treated as sRGB.
    ///
    /// Grayscale images stay grayscale, and get a grayscale version of the target profile
    /// with the same tone curve, as an RGB profile cannot describe them.
    ///
    /// **Note:** This requires the `cms` feature to be enabled in your `Cargo.toml`.
    ///
    /// # Arguments
    ///
    /// * `target_profile` - A `ColorProfiles` enum variant specifying the destination color space.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the transformed pixel data and updated embedded metadata,
    /// or an error if:
    /// - the image bit depth or colorspace is unsupported by the CMS engine.
    /// - the internal color transform fails to build or execute.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation or profile encoding fails.
    #[cfg(feature = "cms")]
    fn color_transform(
        self, target_profile: crate::color_transform::ColorProfiles,
    ) -> Result<Self, ImageErrors>;
    /// Applies a 2D convolution matrix to the image.
    ///
    /// Convolution recalculates each pixel based on a weighted matrix (kernel) of its
    /// neighbors. This is useful for custom blurs, sharpening, and edge detection.
    ///
    /// # Arguments
    ///
    /// * `weights` - A 1D `Vec<f32>` representing the 2D matrix. Its length **must** be
    ///   exactly `9` (3x3), `25` (5x5), or `49` (7x7).
    /// * `scale` - A multiplier applied to the final convolution sum. Usually set to
    ///   `1.0 / sum_of_weights` to preserve image brightness.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the convolution applied, or an error if:
    /// - the `weights` vector length is not 9, 25, or 49.
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn convolve(self, weights: Vec<f32>, scale: f32) -> Result<Self, ImageErrors>;
    /// Adjusts the contrast of the image.
    ///
    /// # Arguments
    ///
    /// * `contrast` - The contrast adjustment level.
    ///   - Values `> 0.0` increase contrast.
    ///   - Values `< 0.0` decrease contrast.
    ///   - `0.0` results in no change.
    ///   - The practical working range is typically `-255.0` to `255.0`.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with adjusted contrast, or an error if:
    /// - the image bit depth is unsupported (currently only supports 8-bit images).
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn contrast(self, contrast: f32) -> Result<Self, ImageErrors>;
    /// Draws `source` onto this image with its top-left corner at `position`.
    ///
    /// `self` is the destination (background) and keeps its size; any part of
    /// `source` that falls outside it is clipped.
    ///
    /// # Arguments
    ///
    /// * `source` - The image to draw. Must have the same depth and colorspace as
    ///   `self`, but may be any size. It is only borrowed, so it can be reused.
    /// * `method` - How source and destination pixels combine: a Porter-Duff operator
    ///   such as [`CompositeMethod::Over`], or a blend mode. See [`CompositeMethod`].
    /// * `position` - `(x, y)` of the source's top-left corner in this image.
    ///
    /// # Returns
    ///
    /// Returns the composited `Image`, or an error if the two images differ in
    /// depth or colorspace.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn composite(
        self, source: &Self, method: CompositeMethod, position: (usize, usize),
    ) -> Result<Self, ImageErrors>;
    /// Draws `source` onto this image, placed by `gravity` (centered, or in a corner).
    ///
    /// Like [`composite`](Self::composite), but the position is worked out from the
    /// sizes of the two images.
    ///
    /// # Arguments
    ///
    /// * `source` - The image to draw. Must have the same depth and colorspace as `self`.
    ///   It is only borrowed, so it can be reused.
    /// * `method` - How source and destination pixels combine. See [`CompositeMethod`].
    /// * `gravity` - Where to place `source`. See [`Gravity`].
    ///
    /// # Returns
    ///
    /// Returns the composited `Image`, or an error if the two images differ in
    /// depth or colorspace.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn composite_gravity(
        self, source: &Self, method: CompositeMethod, gravity: Gravity,
    ) -> Result<Self, ImageErrors>;
    /// Crops the image to a specified rectangular region.
    ///
    /// # Arguments
    ///
    /// * `width` - The width of the newly cropped image.
    /// * `height` - The height of the newly cropped image.
    /// * `x` - The horizontal starting offset from the left edge of the original image.
    /// * `y` - The vertical starting offset from the top edge of the original image.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` containing only the cropped pixels, or an error if:
    /// - the requested crop window falls outside the bounds of the original image.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the crop boundaries are invalid or the underlying operation fails.
    fn crop(self, width: usize, height: usize, x: usize, y: usize) -> Result<Self, ImageErrors>;
    /// Adjusts the exposure and black level of the image.
    ///
    /// # Arguments
    ///
    /// * `exposure` - A linear multiplier applied to the pixel values.
    ///   - `1.0` means no change.
    ///   - `2.0` doubles the brightness.
    ///   - `0.5` halves the brightness.
    /// * `black` - The black level offset, normalized between `0.0` and `1.0`.
    ///   It is scaled automatically depending on the image's bit depth (e.g., multiplied
    ///   by 255 for 8-bit images).
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with adjusted exposure, or an error if:
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn exposure(self, exposure: f32, black: f32) -> Result<Self, ImageErrors>;
    /// Applies a custom mathematical expression to every pixel in the image.
    ///
    /// This uses a JIT-compiled expression evaluator to process images procedurally.
    /// You can write equations using pixel coordinates (`i`, `j`), image dimensions (`w`, `h`),
    /// specific color channels (`r`, `g`, `b`), or global statistics (`img_mean`).
    ///
    /// **Note:** This requires the `exmex` feature to be enabled.
    ///
    /// # Arguments
    ///
    /// * `expression` - A string representing the mathematical equation. You can prefix
    ///   it with a channel target (e.g., `"r: val * 1.2"`) to isolate the effect.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the expression applied, or an error if:
    /// - the expression string is mathematically invalid or contains unknown variables.
    /// - the image colorspace is incompatible with the requested variables.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if parsing the expression fails.
    #[cfg(feature = "fx")]
    fn fx<S: Into<String>>(self, expression: S) -> Result<Self, ImageErrors>;
    /// Applies gamma correction to the image.
    ///
    /// Gamma correction adjusts the overall brightness of the image's midtones without
    /// clipping the absolute black or white pixels.
    ///
    /// # Arguments
    ///
    /// * `value` - The gamma value to apply.
    ///   - Values `< 1.0` will lighten the image.
    ///   - Values `> 1.0` will darken the image.
    ///   - Typical ranges are between `0.8` and `2.4`.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with gamma correction applied, or an error if:
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn gamma(self, value: f32) -> Result<Self, ImageErrors>;
    /// Applies a fast Gaussian blur to the image.
    ///
    /// This uses an optimized 3-pass box blur approximation that provides near-perfect
    /// Gaussian smoothing but runs in constant time $O(1)$ relative to the blur radius.
    ///
    /// # Arguments
    ///
    /// * `sigma` - The standard deviation of the Gaussian distribution.
    ///   - A higher `sigma` creates a stronger, wider blur.
    ///   - A `sigma` of `0.0` or less results in no blur.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the blur applied, or an error if:
    /// - `sigma` is NaN or infinite, or larger than about `208`.
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn gaussian_blur(self, sigma: f32) -> Result<Self, ImageErrors>;

    /// Adjusts the Hue, Saturation, and Value of the image.
    ///
    /// This converts the image to RGBA temporarily to safely matrix-multiply the color
    /// channels without altering the alpha channel, then returns it to its original colorspace.
    ///
    /// # Arguments
    ///
    /// * `hue` - The hue rotation in degrees (typically `0.0` to `360.0`).
    /// * `saturation` - The saturation multiplier.
    ///   - `0.0` produces a grayscale image.
    ///   - `1.0` leaves saturation unchanged.
    ///   - `> 1.0` increases vibrancy.
    /// * `lightness` - The value/brightness multiplier.
    ///   - `0.0` produces a black image.
    ///   - `1.0` leaves brightness unchanged.
    ///   - `> 1.0` makes the image brighter.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the color adjustments applied, or an error if:
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn hsv_adjust(self, hue: f32, saturation: f32, lightness: f32) -> Result<Self, ImageErrors>;
    /// Converts the image between linear and gamma-encoded color spaces.
    ///
    /// Mathematical image operations generally yield more physically accurate results
    /// when performed on linear pixel data. Use this method to safely convert your image
    /// back and forth.
    ///
    /// # Arguments
    ///
    /// * `transfer_function` - The specific transfer curve to use (e.g., `TransferFunction::Srgb`).
    /// * `conversion_type` - Whether to linearize the image (`GammaToLinear`) or encode it (`LinearToGamma`).
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the transfer curve applied and its internal `is_linear`
    /// metadata updated. The result keeps the image's depth, so on 8- and 16-bit images
    /// a round trip through linear light loses precision in dark tones; convert to `f32`
    /// first if that matters (see [`TransferCurve`]'s Precision section).
    ///
    /// Returns an error if:
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn transfer_curve(
        self, transfer_function: TransferFunction, conversion_type: ConversionType,
    ) -> Result<Self, ImageErrors>;
    /// Inverts the colors of the image, producing a negative.
    ///
    /// This mathematically subtracts every pixel's color value from the maximum
    /// value allowed by the image's bit depth. The alpha channel is ignored.
    ///
    /// # Arguments
    ///
    /// This method takes no additional arguments.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with inverted colors, or an error if:
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn invert(self) -> Result<Self, ImageErrors>;
    /// Applies a median filter to reduce noise while preserving edges.
    ///
    /// The median filter evaluates a window of `(2 * radius + 1)` squared pixels around
    /// each target pixel and replaces it with the median value. It is particularly
    /// useful for removing speckle or salt-and-pepper noise.
    ///
    /// # Arguments
    ///
    /// * `radius` - The radius of the neighboring area to search. A radius of `0` or `1`
    ///   does nothing. A radius of `2` results in a 5x5 search window.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the median filter applied, or an error if:
    /// - the image bit depth is unsupported (currently only supports `U8` and `U16`).
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn median_blur(self, radius: usize) -> Result<Self, ImageErrors>;
    /// Finds edges: every pixel becomes how much it differs from the surrounding pixels.
    ///
    /// Each pixel is replaced by its value times the number of its neighbours, minus the
    /// sum of the neighbours, in a square window. Flat areas become black and edges
    /// light. Outside the image, the edge pixels repeat. Each channel is changed on its
    /// own.
    ///
    /// # Arguments
    ///
    /// * `radius` - The window is `2 * ceil(radius) + 1` pixels wide, so `1.0` is 3x3 and
    ///   `2.0` is 5x5. `0.0` picks a 5x5 window.
    ///
    /// # Alpha
    ///
    /// Alpha is left alone, unless the channel mask names it.
    ///
    /// # Errors
    ///
    /// Returns an error if the window would be wider than 255 pixels, or the depth is
    /// not supported.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::FilterExt;
    ///
    /// // a flat image has no edges
    /// let image = Image::fill(200_u8, ColorSpace::RGB, 32, 32).edge(1.0)?;
    /// assert!(image.flatten_to_u8()[0].iter().all(|&v| v == 0));
    /// # Ok::<(), zune_image::errors::ImageErrors>(())
    /// ```
    ///
    /// # ImageMagick
    ///
    /// Equivalent to ImageMagick's `-edge radius`. ImageMagick also finds the edges of
    /// alpha, which makes an opaque image transparent; a channel mask that names alpha
    /// does the same here. For images with transparency the colors differ, as
    /// ImageMagick weighs them by alpha.
    fn edge(self, radius: f64) -> Result<Self, ImageErrors>;
    /// Makes the image look raised, as if it were pressed into metal.
    ///
    /// The image is convolved along the diagonal from the bottom left to the top right,
    /// with weights from a Gaussian, and then equalized as [`equalize`](Self::equalize)
    /// does. Strips of the image are done in parallel.
    ///
    /// # Arguments
    ///
    /// * `radius` - The kernel is `2 * ceil(radius) + 1` pixels wide. With `0.0`, it is as
    ///   wide as `sigma` needs.
    /// * `sigma` - The standard deviation of the Gaussian, in pixels. `1.0` is a good
    ///   start.
    ///
    /// # Alpha
    ///
    /// Alpha is left alone, unless the channel mask names it.
    ///
    /// # Errors
    ///
    /// Returns an error if the kernel would be wider than 255 pixels, or the image is not
    /// RGB or grayscale.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::FilterExt;
    ///
    /// let image = Image::fill(90_u8, ColorSpace::RGB, 32, 32).emboss(1.0, 1.0)?;
    /// # Ok::<(), zune_image::errors::ImageErrors>(())
    /// ```
    ///
    /// # ImageMagick
    ///
    /// Equivalent to ImageMagick's `-emboss radius` or `-emboss radiusxsigma`, whose
    /// sigma is `1.0` when it is left out. For images with transparency the colors
    /// differ, as ImageMagick weighs them by alpha.
    fn emboss(self, radius: f64, sigma: f64) -> Result<Self, ImageErrors>;
    /// Spreads the values over the whole range, so that each part of it is used by about
    /// as many pixels (histogram equalization).
    ///
    /// The histogram is of the brightness of the pixels (Rec. 709 luma of the values as
    /// they are), and every channel is changed with it, which keeps the colors close to
    /// what they were. Brightness below that of the darkest pixels becomes 0, and that of
    /// the lightest the largest value. To give every channel its own histogram, use
    /// [`Equalize::per_channel`](crate::equalize::Equalize::per_channel).
    ///
    /// # Alpha
    ///
    /// Alpha is left alone, unless the channel mask names it. It is then changed with the
    /// same histogram.
    ///
    /// # Errors
    ///
    /// Returns an error if the image is not RGB or grayscale, or the depth is not
    /// supported.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::FilterExt;
    ///
    /// let image = Image::from_u8(&[10, 20, 30, 40], 4, 1, ColorSpace::Luma).equalize()?;
    /// assert_eq!(image.flatten_to_u8()[0], [64, 128, 191, 255]);
    /// # Ok::<(), zune_image::errors::ImageErrors>(())
    /// ```
    ///
    /// # ImageMagick
    ///
    /// Equivalent to ImageMagick's `-equalize`. With `-channel`, ImageMagick gives each
    /// channel its own histogram, which is
    /// [`Equalize::per_channel`](crate::equalize::Equalize::per_channel).
    fn equalize(self) -> Result<Self, ImageErrors>;
    /// Reduces speckle noise while keeping edges.
    ///
    /// Uses Crimmins' hull algorithm: single pixels that are lighter or darker than their
    /// neighbours are moved towards them, one 8 bit level per step, in four directions.
    /// Each channel is changed on its own. Outside the image counts as black, so the
    /// pixels at the edges get a little darker.
    ///
    /// # Alpha
    ///
    /// Alpha is left alone, unless the channel mask names it.
    ///
    /// # Errors
    ///
    /// Returns an error if the depth is not supported.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::FilterExt;
    ///
    /// // one light pixel in a gray image
    /// let mut pixels = vec![100_u8; 9 * 9];
    /// pixels[40] = 200;
    /// let image = Image::from_u8(&pixels, 9, 9, ColorSpace::Luma).despeckle()?;
    /// assert!(image.flatten_to_u8()[0][40] < 200);
    /// # Ok::<(), zune_image::errors::ImageErrors>(())
    /// ```
    ///
    /// # ImageMagick
    ///
    /// Equivalent to ImageMagick's `-despeckle`.
    fn despeckle(self) -> Result<Self, ImageErrors>;
    /// Makes `black` black and `white` white, and stretches the values between them over
    /// the whole range, with a gamma correction.
    ///
    /// Values below `black` become 0, and above `white` the largest value. Each value is
    /// mapped as `((value - black) / (white - black)) ^ (1 / gamma)`, then rounded.
    ///
    /// For the opposite, which makes black `black` and white `white` and so lowers the
    /// contrast, use [`Level::inverse`](crate::level::Level::inverse).
    ///
    /// # Arguments
    ///
    /// * `black` - The black point, as a fraction of the largest value: `0.1` is 10%,
    ///   about 26 in an 8 bit image.
    /// * `white` - The white point, as a fraction of the largest value.
    /// * `gamma` - `1.0` for none. Above 1 lightens the middle values, below 1 darkens
    ///   them.
    ///
    /// # Alpha
    ///
    /// Alpha is left alone, unless the channel mask names it.
    ///
    /// # Errors
    ///
    /// Returns an error if a value is not a finite number, or the depth is not supported.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::FilterExt;
    ///
    /// let image = Image::from_u8(&[0, 25, 128, 230], 4, 1, ColorSpace::Luma)
    ///     .level(0.1, 0.9, 1.0)?;
    /// assert_eq!(image.flatten_to_u8()[0], [0, 0, 128, 255]);
    /// # Ok::<(), zune_image::errors::ImageErrors>(())
    /// ```
    ///
    /// # ImageMagick
    ///
    /// Equivalent to ImageMagick's `-level black,white,gamma` with percentages:
    /// `-level 10%,90%,1.2` is `level(0.1, 0.9, 1.2)`. `+level` is
    /// [`Level::inverse`](crate::level::Level::inverse).
    fn level(self, black: f64, white: f64, gamma: f64) -> Result<Self, ImageErrors>;
    /// Stretches the image so that its darkest value becomes black and its lightest
    /// white.
    ///
    /// The darkest and lightest values of all channels together are used, so the colors
    /// don't change. To stretch each channel on its own, which also removes a color
    /// cast, use [`AutoLevel::per_channel`](crate::level::AutoLevel::per_channel).
    ///
    /// # Alpha
    ///
    /// Alpha is left alone, and doesn't count, unless the channel mask names it.
    ///
    /// # Errors
    ///
    /// Returns an error if the depth is not supported.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::FilterExt;
    ///
    /// let image = Image::from_u8(&[50, 100, 200], 3, 1, ColorSpace::Luma).auto_level()?;
    /// assert_eq!(image.flatten_to_u8()[0], [0, 85, 255]);
    /// # Ok::<(), zune_image::errors::ImageErrors>(())
    /// ```
    ///
    /// # ImageMagick
    ///
    /// Equivalent to ImageMagick's `-auto-level`. With `-channel`, ImageMagick stretches
    /// each channel on its own, which is
    /// [`AutoLevel::per_channel`](crate::level::AutoLevel::per_channel).
    fn auto_level(self) -> Result<Self, ImageErrors>;
    /// Smooths flat areas and keeps edges.
    ///
    /// Every pixel becomes a weighted average of the pixels in a `width` x `height`
    /// window around it. A pixel counts more the nearer it is (a Gaussian of a quarter of
    /// the window's diagonal, in pixels) and the closer its brightness is (a Gaussian of
    /// the diagonal, in 8 bit levels). As the brightness of whole pixels is compared, all
    /// channels are blurred the same way. Outside the image, the edge pixels repeat. To
    /// choose the sigmas, use
    /// [`BilateralBlur::with_sigmas`](crate::bilateral_blur::BilateralBlur::with_sigmas).
    ///
    /// Small windows are summed directly. Large ones, where that would cost more, are
    /// approximated with layers of brightness that are blurred separably, so the cost
    /// grows with `width + height` rather than `width * height`. See
    /// [`BilateralBlur`](crate::bilateral_blur::BilateralBlur).
    ///
    /// This is a different filter from [`bilateral_filter`](Self::bilateral_filter),
    /// which compares each channel on its own in a round window.
    ///
    /// # Arguments
    ///
    /// * `width` - The width of the window in pixels, `0` is the same as `1`.
    /// * `height` - The height of the window in pixels.
    ///
    /// # Alpha
    ///
    /// Alpha doesn't change the weights, and is left alone unless the channel mask names
    /// it.
    ///
    /// # Errors
    ///
    /// Returns an error if the window is larger than 255x255, or the image is not RGB or
    /// grayscale.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::FilterExt;
    ///
    /// let image = Image::fill(120_u8, ColorSpace::RGB, 32, 32).bilateral_blur(5, 5)?;
    /// # Ok::<(), zune_image::errors::ImageErrors>(())
    /// ```
    ///
    /// # ImageMagick
    ///
    /// Equivalent to ImageMagick's `-bilateral-blur widthxheight`. Its
    /// `+intensity-sigma+spatial-sigma` are
    /// [`BilateralBlur::with_sigmas`](crate::bilateral_blur::BilateralBlur::with_sigmas).
    /// ImageMagick weighs colors by alpha, which makes them lighter next to transparent
    /// pixels.
    fn bilateral_blur(self, width: usize, height: usize) -> Result<Self, ImageErrors>;
    /// Moves the image and wraps it around: what moves out on one side comes back in on
    /// the other.
    ///
    /// # Arguments
    ///
    /// * `x` - Pixels to move to the right, negative to the left.
    /// * `y` - Pixels to move down, negative up.
    ///
    /// Moving by the width or height, or a multiple of it, changes nothing.
    ///
    /// # Errors
    ///
    /// Returns an error if the depth is not supported.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::FilterExt;
    ///
    /// let image = Image::from_u8(&[1, 2, 3], 3, 1, ColorSpace::Luma).roll(1, 0)?;
    /// assert_eq!(image.flatten_to_u8()[0], [3, 1, 2]);
    /// # Ok::<(), zune_image::errors::ImageErrors>(())
    /// ```
    ///
    /// # ImageMagick
    ///
    /// Equivalent to ImageMagick's `-roll +x+y`.
    fn roll(self, x: i64, y: i64) -> Result<Self, ImageErrors>;
    /// Inserts columns and rows of one color.
    ///
    /// The image becomes `width` wider and `height` higher. The new columns start at `x`
    /// and the new rows at `y`; what was there moves right and down.
    ///
    /// # Arguments
    ///
    /// * `width` - How many columns to insert, `0` for none.
    /// * `height` - How many rows to insert, `0` for none.
    /// * `x`, `y` - Where they start. They are limited to the image's size, so a large
    ///   value adds them at the right or bottom edge.
    /// * `color` - Red, green, blue and alpha, from 0 to 1. Alpha is ignored for images
    ///   without it, and grayscale images get the color's brightness, so convert them to
    ///   RGB first for a color.
    ///
    /// # Errors
    ///
    /// Returns an error if the image would be too large, or is not RGB or grayscale.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::FilterExt;
    ///
    /// // a black column between the two pixels
    /// let image = Image::from_u8(&[1, 2], 2, 1, ColorSpace::Luma)
    ///     .splice(1, 0, 1, 0, [0.0, 0.0, 0.0, 1.0])?;
    /// assert_eq!(image.flatten_to_u8()[0], [1, 0, 2]);
    /// # Ok::<(), zune_image::errors::ImageErrors>(())
    /// ```
    ///
    /// # ImageMagick
    ///
    /// Equivalent to ImageMagick's `-splice widthxheight+x+y` with `-background color`,
    /// without `-gravity`.
    fn splice(
        self, width: usize, height: usize, x: usize, y: usize, color: [f32; 4],
    ) -> Result<Self, ImageErrors>;
    /// Removes columns and rows: `width` columns starting at `x`, and `height` rows
    /// starting at `y`. The rest moves together.
    ///
    /// # Arguments
    ///
    /// * `width` - How many columns to remove, `0` for none. Columns past the right edge
    ///   are not counted.
    /// * `height` - How many rows to remove, `0` for none. Rows past the bottom are not
    ///   counted.
    /// * `x`, `y` - Where they start.
    ///
    /// # Errors
    ///
    /// Returns an error if `x` or `y` is past the image, or nothing would be left.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::FilterExt;
    ///
    /// let image = Image::from_u8(&[1, 2, 3], 3, 1, ColorSpace::Luma).chop(1, 0, 1, 0)?;
    /// assert_eq!(image.flatten_to_u8()[0], [1, 3]);
    /// # Ok::<(), zune_image::errors::ImageErrors>(())
    /// ```
    ///
    /// # ImageMagick
    ///
    /// Equivalent to ImageMagick's `-chop widthxheight+x+y` without `-gravity`.
    /// ImageMagick warns and leaves the image as it is where this returns an error.
    fn chop(self, width: usize, height: usize, x: usize, y: usize) -> Result<Self, ImageErrors>;
    /// Mirrors the image along a central axis.
    ///
    /// This creates perfect symmetry by duplicating one half of the image and
    /// reflecting it over the center line onto the other half.
    ///
    /// # Arguments
    ///
    /// * `mode` - A [`MirrorMode`] specifying which half of the image to preserve and reflect.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the mirror effect applied, or an error if:
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn mirror(self, mode: MirrorMode) -> Result<Self, ImageErrors>;

    /// Converts the image to or from a premultiplied alpha state.
    ///
    /// Premultiplying multiplies the RGB channels by the alpha channel. This is
    /// often required by graphics APIs (like WebGL or Vulkan) and provides better
    /// results when scaling images. Un-premultiplying reverses this process.
    ///
    /// If the image lacks an alpha channel, or is already in the requested state,
    /// this does nothing.
    ///
    /// # Arguments
    ///
    /// * `to` - The target `AlphaState` (`PreMultiplied` or `NonPreMultiplied`).
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the alpha state converted, or an error if:
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn premultiply_alpha(self, to: AlphaState) -> Result<Self, ImageErrors>;
    /// Resizes the image using a specified dimension constraint and resampling algorithm.
    ///
    /// This method automatically handles linear color space conversions and alpha
    /// premultiplication to guarantee mathematically accurate, high-quality scaling.
    ///
    /// # Arguments
    ///
    /// * `dims` - A `ResizeDimensions` variant defining how the target size should be calculated
    ///   (e.g., preserving aspect ratio, forcing dimensions, scaling by percentage).
    /// * `method` - The `ResizeMethod` algorithm to use (e.g., `Lanczos3` for quality, `Bilinear` for speed).
    ///
    /// # Returns
    ///
    /// Returns a new `Image` scaled to the calculated dimensions, or an error if:
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail during linearization or resampling.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying resizing or color space conversions fail.
    fn resize(self, dims: ResizeDimensions, method: ResizeMethod) -> Result<Self, ImageErrors>;
    /// Rotates the image by an arbitrary angle in degrees.
    ///
    /// The image's bounding box is automatically expanded to fit the rotated image.
    /// Orthogonal angles (90, 180, 270) are highly optimized and bypass trigonometric math.
    ///
    /// # Arguments
    ///
    /// * `angle` - The clockwise rotation angle in degrees.
    /// * `bg_color` - A normalized value (`0.0` to `1.0`) for the exposed background corners.
    ///   Use `0.0` for black/transparent, or `1.0` for white/opaque.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` containing the rotated pixels, or an error if:
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn rotate(self, angle: f32, bg_color: f32) -> Result<Self, ImageErrors>;
    /// Detects edges with the Scharr operator.
    ///
    /// Like [`sobel`](Self::sobel), but with kernel weights that are more
    /// rotationally symmetric, giving more accurate gradients on diagonal edges.
    ///
    /// # Arguments
    ///
    /// This method takes no additional arguments.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` holding the gradient magnitude, or an error if:
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn scharr(self) -> Result<Self, ImageErrors>;
    /// Sharpens the image using an Unsharp Mask.
    ///
    /// This enhances edges and local contrast by comparing the image to a blurred
    /// version of itself and amplifying the differences.
    ///
    /// # Arguments
    ///
    /// * `sigma` - The radius of the Gaussian blur used to find edges. `1.0` to `3.0` is typical.
    /// * `threshold` - The minimum difference (0-65535) required to sharpen a pixel. Use higher
    ///   values to avoid sharpening noise.
    /// * `percentage` - The strength of the sharpening (e.g., `100` = 100% strength).
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the sharpening applied, or an error if:
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn sharpen(self, sigma: f32, threshold: u16, percentage: u8) -> Result<Self, ImageErrors>;
    /// Replaces each pixel with a statistic of its neighborhood.
    ///
    /// # Arguments
    ///
    /// * `radius` - The neighborhood is the `(2 * radius + 1)²` window around each pixel.
    /// * `operation` - The statistic to compute: minimum, maximum, mean, gradient
    ///   (max − min) or contrast. See [`SpatialOperations`].
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the filter applied, or an error if:
    /// - the image bit depth is unsupported (currently `U8` and `U16`).
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn spatial(self, radius: usize, operation: SpatialOperations) -> Result<Self, ImageErrors>;
    /// Linearly stretches the contrast of the image.
    ///
    /// This remaps the image's tonal range so that the specified `lower` value becomes
    /// completely black, the `upper` value becomes completely white, and everything in
    /// between is stretched linearly.
    ///
    /// # Arguments
    ///
    /// * `lower` - The value below which all pixels will be clamped to minimum (black).
    /// * `upper` - The value above which all pixels will be clamped to maximum (white).
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with stretched contrast, or an error if:
    /// - `upper` is not strictly greater than `lower`.
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn stretch_contrast(self, lower: f32, upper: f32) -> Result<Self, ImageErrors>;
    /// Applies a fixed-level threshold to the image.
    ///
    /// This is used to binarize images, truncate highlights, or drop low-intensity
    /// shadows depending on the chosen `ThresholdMethod`. It is highly recommended
    /// to convert the image to Grayscale before using this.
    ///
    /// # Arguments
    ///
    /// * `threshold` - The cutoff value. This is automatically clamped and cast to the
    ///   image's underlying bit depth (e.g., `0.0` to `255.0` for 8-bit).
    /// * `method` - The `ThresholdMethod` defining how pixels above and below the cutoff are treated.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the threshold applied, or an error if:
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn threshold(self, threshold: f32, method: ThresholdMethod) -> Result<Self, ImageErrors>;
    /// Transposes the image, swapping its rows and columns.
    ///
    /// This reflects the pixels across the top-left to bottom-right diagonal.
    /// The width and height of the image will be swapped.
    ///
    /// # Arguments
    ///
    /// This method takes no additional arguments.
    ///
    /// # Returns
    ///
    /// Returns a new `Image` with the transposed pixels, or an error if:
    /// - the image bit depth is unsupported.
    /// - internal operation invariants fail.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn transpose(self) -> Result<Self, ImageErrors>;
    
    /// Detect edges with the Sobel operator.
    ///
    /// See [`Sobel`](crate::sobel::Sobel).
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    fn sobel(self) -> Result<Self, ImageErrors>;

    /// Joins this image and `images` into one, side by side or top to bottom.
    ///
    /// The images are placed in order, starting with this one and with no gap between
    /// them. The result is as wide (or tall) as all of them together, and as tall (or
    /// wide) as the largest. Smaller images are aligned to the top (or left), and the
    /// space left over is zero: black, or transparent if the images have alpha.
    ///
    /// To leave a gap or overlap the images, use [`smush`](Self::smush).
    ///
    /// # Arguments
    ///
    /// * `images` - The images to join to this one. They must have the same depth and
    ///   colorspace as `self`, but may be any size. They are only borrowed, so they can
    ///   be reused.
    /// * `direction` - [`AppendDirection::Horizontal`] places the images left to right,
    ///   [`AppendDirection::Vertical`] top to bottom.
    ///
    /// # Returns
    ///
    /// Returns the joined `Image`. It is a new image without the metadata of the
    /// originals, such as EXIF data and ICC profiles.
    ///
    /// If any of the images is animated, so is the result, with the frames, delays and loop
    /// count of the longest one. Images with fewer frames repeat their last one, so still
    /// images are on every frame.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if:
    /// - `images` is empty.
    /// - the images differ in depth or colorspace.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::errors::ImageErrors;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::append::AppendDirection;
    /// use zune_imageprocs::FilterExt;
    ///
    /// let left = Image::fill(0_u8, ColorSpace::RGB, 100, 80);
    /// let right = Image::fill(255_u8, ColorSpace::RGB, 50, 60);
    ///
    /// let joined = left.append(&[right], AppendDirection::Horizontal)?;
    /// assert_eq!(joined.dimensions(), (150, 80));
    /// # Ok::<(), ImageErrors>(())
    /// ```
    fn append(self, images: &[Self], direction: AppendDirection) -> Result<Self, ImageErrors>;
    /// Joins this image and `images` into one, with a gap or an overlap between them.
    ///
    /// Like [`append`](Self::append), but `offset` pixels apart. Gaps, and the space
    /// next to images smaller than the largest, are zero: black, or transparent if the
    /// images have alpha. Where images overlap, the later one replaces the earlier one,
    /// without blending; use [`composite`](Self::composite) for that.
    ///
    /// # Arguments
    ///
    /// * `images` - The images to join to this one. They must have the same depth and
    ///   colorspace as `self`, but may be any size. They are only borrowed, so they can
    ///   be reused.
    /// * `direction` - [`SmushDirection::Horizontal`] places the images left to right,
    ///   [`SmushDirection::Vertical`] top to bottom.
    /// * `offset` - The distance between an image and the next, in pixels.
    ///   - Positive values leave a gap.
    ///   - `0` places them edge to edge.
    ///   - Negative values overlap them.
    ///
    /// # Returns
    ///
    /// Returns the joined `Image`, or `self` unchanged if `images` is empty. The joined
    /// image has only the first frame of animated images, and no metadata such as EXIF
    /// data and ICC profiles.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the images differ in depth or colorspace.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::errors::ImageErrors;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::smush::SmushDirection;
    /// use zune_imageprocs::FilterExt;
    ///
    /// let photo = Image::fill(200_u8, ColorSpace::RGB, 100, 80);
    /// let others = [photo.clone(), photo.clone()];
    ///
    /// // a contact sheet of three photos, 10 pixels apart
    /// let sheet = photo.clone().smush(&others, SmushDirection::Vertical, 10)?;
    /// assert_eq!(sheet.dimensions(), (100, 3 * 80 + 2 * 10));
    ///
    /// // each photo covers the last 20 pixels of the one before
    /// let strip = photo.smush(&others, SmushDirection::Horizontal, -20)?;
    /// assert_eq!(strip.dimensions(), (3 * 100 - 2 * 20, 80));
    /// # Ok::<(), ImageErrors>(())
    /// ```
    fn smush(
        self, images: &[Self], direction: SmushDirection, offset: i32,
    ) -> Result<Self, ImageErrors>;
    /// Recolors the image with a Hald color lookup table (CLUT).
    ///
    /// A Hald CLUT is an image that holds the output color for a grid of input colors.
    /// It is a common way to share film simulations and color grades: apply the edits to
    /// an unchanged (identity) CLUT in any editor, and the result gives other images the
    /// same look. Colors between those of the grid are interpolated.
    ///
    /// Alpha is kept as it is. In `f32` images, values above `1.0` are clamped, as the table
    /// ends there.
    ///
    /// # Arguments
    ///
    /// * `clut` - The lookup table. It must be square, with a side that is the cube of its
    ///   level: `64x64` for level 4, `512x512` for level 8. Its depth and colorspace may
    ///   differ from those of `self`. It is only borrowed, so it can be reused.
    ///
    /// # Returns
    ///
    /// Returns the recolored `Image`, in the depth and colorspace it had. Only grayscale
    /// images change theirs, to be able to hold the colors of the CLUT: `Luma` becomes
    /// `RGB`, and `LumaA` becomes `RGBA`.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if:
    /// - `clut` is not square, or its side is not a cube.
    /// - the colorspace of either image cannot be converted to RGB.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::errors::ImageErrors;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::FilterExt;
    ///
    /// // An identity CLUT of level 4: 16 steps per channel, red changing fastest.
    /// // Usually this is a file, opened with `Image::open`
    /// let identity = Image::from_fn::<u8, _>(64, 64, ColorSpace::RGB, |y, x, pixel| {
    ///     let index = y * 64 + x;
    ///     pixel[0] = (index % 16 * 17) as u8;
    ///     pixel[1] = (index / 16 % 16 * 17) as u8;
    ///     pixel[2] = (index / 256 * 17) as u8;
    /// });
    /// // the look to apply, here a negative
    /// let look = identity.invert()?;
    ///
    /// let image = Image::fill(55_u8, ColorSpace::RGB, 32, 32).hald_clut(&look)?;
    /// assert_eq!(image.flatten_to_u8()[0][0], 200);
    /// # Ok::<(), ImageErrors>(())
    /// ```
    fn hald_clut(self, clut: &Self) -> Result<Self, ImageErrors>;
    /// Converts the image's colors into the ICC profile `icc`, and embeds it.
    ///
    /// The pixels are converted from the profile embedded in the image, or from sRGB if
    /// there is none, so the image looks the same in the new profile. Use this for
    /// profiles you have as a file, such as that of a printer. For common ones, see
    /// [`color_transform`](Self::color_transform).
    ///
    /// To embed a profile without converting the pixels, use
    /// [`ImageMetadata::set_icc_chunk`](zune_image::metadata::ImageMetadata::set_icc_chunk).
    ///
    /// **Note:** This requires the `cms` feature, which is on by default.
    ///
    /// # Arguments
    ///
    /// * `icc` - The destination profile: the contents of a `.icc` or `.icm` file, or the
    ///   profile of another image.
    ///
    /// # Returns
    ///
    /// Returns the converted `Image`, with `icc` as its embedded profile.
    ///
    /// Grayscale images stay grayscale. If `icc` is an RGB profile, which cannot describe
    /// them, a grayscale version of it with the same tone curve is used and embedded.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if:
    /// - `icc`, or the profile embedded in the image, is not a valid ICC profile.
    /// - the image is not `RGB`, `RGBA`, `Luma` or `LumaA`.
    /// - the image is in color and one of the profiles is a grayscale one.
    /// - the image is grayscale and one of the profiles has no tone curve.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::errors::ImageErrors;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::color_transform::ColorProfiles;
    /// use zune_imageprocs::FilterExt;
    ///
    /// // convert an image to the same profile as another one
    /// let reference = Image::fill(128_u8, ColorSpace::RGB, 16, 16)
    ///     .color_transform(ColorProfiles::DisplayP3)?;
    /// let icc = reference.metadata().icc_chunk().unwrap().clone();
    ///
    /// let image = Image::fill(200_u8, ColorSpace::RGB, 16, 16).icc_transform(icc.clone())?;
    /// assert_eq!(image.metadata().icc_chunk(), Some(&icc));
    /// # Ok::<(), ImageErrors>(())
    /// ```
    #[cfg(feature = "cms")]
    fn icc_transform(self, icc: Vec<u8>) -> Result<Self, ImageErrors>;
    /// Adds a border around the image.
    ///
    /// The image grows by the size of the border; its own pixels do not change.
    /// [`trim`](Self::trim) does the reverse.
    ///
    /// # Arguments
    ///
    /// * `pad` - The size of the border and what it is filled with.
    ///   - [`Pad::new`] takes one size for the left and right and one for the top and
    ///     bottom, [`Pad::new_sides`] one for each side.
    ///   - With [`PadMethod::Constant`](crate::pad::PadMethod::Constant) the border has a
    ///     single color: zero, unless [`Pad::with_fill`] or [`Pad::with_fill_rgba`] sets
    ///     another one.
    ///   - With [`PadMethod::Replicate`](crate::pad::PadMethod::Replicate) it repeats the
    ///     pixels at the edge of the image.
    ///
    /// # Returns
    ///
    /// Returns the `Image` with its border. In animated images, every frame gets one.
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if:
    /// - the fill is an RGBA color and the image is neither RGB nor grayscale.
    /// - the new dimensions overflow.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::errors::ImageErrors;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::pad::{Pad, PadMethod};
    /// use zune_imageprocs::FilterExt;
    ///
    /// let image = Image::fill(0_u8, ColorSpace::RGB, 100, 50);
    ///
    /// // 20 pixels of orange to the left and right, 10 at the top and bottom
    /// let orange = [1.0, 0.5, 0.0, 1.0];
    /// let framed = image
    ///     .clone()
    ///     .pad(Pad::new(20, 10, PadMethod::Constant).with_fill_rgba(orange))?;
    /// assert_eq!(framed.dimensions(), (140, 70));
    ///
    /// // room for a caption below the image: left, top, right, bottom
    /// let captioned = image.pad(Pad::new_sides(0, 0, 0, 30, PadMethod::Constant))?;
    /// assert_eq!(captioned.dimensions(), (100, 80));
    /// # Ok::<(), ImageErrors>(())
    /// ```
    fn pad(self, pad: Pad) -> Result<Self, ImageErrors>;
    /// Cuts away the border around the image, such as the margins of a scan.
    ///
    /// The border is everything that has the color of the top left pixel. The image is
    /// cropped to the smallest rectangle that holds all other pixels, so areas of that
    /// color inside the subject stay.
    ///
    /// # Arguments
    ///
    /// * `fuzz` - How different a color can be from the top left pixel and still count as
    ///   border, from `0.0` to `1.0`.
    ///   - `0.0` cuts away exactly that color only.
    ///   - Around `0.05` also cuts away noise and JPEG artifacts.
    ///   - Large values cut into the subject.
    ///
    /// # Returns
    ///
    /// Returns the trimmed `Image`, which is unchanged if it has no border. If the whole
    /// image is of one color, a single pixel is left. For animated images the first frame
    /// decides, and every frame is cropped the same way.
    ///
    /// To know the rectangle without cropping the image, use
    /// [`Trim::bounding_box`](crate::trim::Trim::bounding_box).
    ///
    /// # Errors
    ///
    /// Returns `ImageErrors` if the underlying operation fails.
    ///
    /// # Example
    ///
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::errors::ImageErrors;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::pad::{Pad, PadMethod};
    /// use zune_imageprocs::FilterExt;
    ///
    /// // a gray page with white margins
    /// let page = Image::fill(100_u8, ColorSpace::RGB, 60, 80);
    /// let scan = page.pad(Pad::new(15, 25, PadMethod::Constant).with_fill(1.0))?;
    /// assert_eq!(scan.dimensions(), (90, 130));
    ///
    /// assert_eq!(scan.trim(0.05)?.dimensions(), (60, 80));
    /// # Ok::<(), ImageErrors>(())
    /// ```
    fn trim(self, fuzz: f32) -> Result<Self, ImageErrors>;

    /// Draws a shape, filled and outlined.
    ///
    /// Coordinates are pixel centers. See the [`draw`](crate::draw) module.
    ///
    /// # Errors
    ///
    /// Returns an error if the shape is not valid, such as a negative radius, or the image is
    /// not RGB or grayscale.
    ///
    /// # Example
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::draw::{Shape, Style};
    /// use zune_imageprocs::FilterExt;
    ///
    /// let image = Image::fill(255_u8, ColorSpace::RGB, 64, 64)
    ///     .draw(Shape::Circle((32.0, 32.0), 20.0), Style::filled([1.0, 0.0, 0.0, 1.0]))?;
    /// # Ok::<(), zune_image::errors::ImageErrors>(())
    /// ```
    #[cfg(feature = "draw")]
    fn draw(self, shape: crate::draw::Shape, style: crate::draw::Style) -> Result<Self, ImageErrors>;

    /// Paints the area around a pixel that has the same color as it, give or take `fuzz`
    /// (0 to 1). See [`FloodFill`](crate::draw::FloodFill) for more ways to do that.
    ///
    /// # Errors
    ///
    /// Returns an error if the image is not RGB or grayscale.
    #[cfg(feature = "draw")]
    fn flood_fill(
        self, position: (i64, i64), paint: crate::draw::Paint, fuzz: f32,
    ) -> Result<Self, ImageErrors>;

    /// Paints every pixel of a color, give or take `fuzz` (0 to 1). See
    /// [`ReplaceColor`](crate::draw::ReplaceColor) for more ways to do that.
    ///
    /// # Errors
    ///
    /// Returns an error if the image is not RGB or grayscale.
    #[cfg(feature = "draw")]
    fn replace_color(
        self, color: [f32; 4], paint: crate::draw::Paint, fuzz: f32,
    ) -> Result<Self, ImageErrors>;

    /// Writes text, one or more lines.
    ///
    /// What the position means depends on the gravity in `look`. See
    /// [`DrawText`](crate::draw::text::DrawText).
    ///
    /// # Errors
    ///
    /// Returns an error if the font can't be found, or the image is not RGB or grayscale.
    #[cfg(feature = "text")]
    fn draw_text(
        self, text: &str, position: (f64, f64), look: crate::draw::text::TextStyle,
        style: crate::draw::Style,
    ) -> Result<Self, ImageErrors>;

    /// Runs a drawing in the MVG language: settings such as `fill red`, and shapes, paths
    /// and text such as `circle 32,32 32,8`. See [`mvg`](crate::draw::mvg) for the
    /// language.
    ///
    /// # Errors
    ///
    /// Returns an error if the drawing is not valid, or the image is not RGB or grayscale.
    ///
    /// # Example
    /// ```
    /// use zune_core::colorspace::ColorSpace;
    /// use zune_image::image::Image;
    /// use zune_imageprocs::FilterExt;
    ///
    /// let image = Image::fill(255_u8, ColorSpace::RGB, 64, 64)
    ///     .draw_mvg("fill none stroke navy stroke-width 3 path 'M 8,50 Q 32,0 56,50'")?;
    /// # Ok::<(), zune_image::errors::ImageErrors>(())
    /// ```
    ///
    /// # ImageMagick
    ///
    /// Equivalent to ImageMagick's `-draw`, except that a drawing can't load images.
    #[cfg(feature = "text")]
    fn draw_mvg(self, drawing: &str) -> Result<Self, ImageErrors>;
}

impl FilterExt for Image {
    fn affine_transform(self, transform: AffineTransform) -> Result<Self, ImageErrors> {
        apply_op(self, transform)
    }
    #[cfg(feature = "exif")]
    fn auto_orient(self) -> Result<Self, ImageErrors> {
        apply_op(self, crate::auto_orient::AutoOrient)
    }
    fn bilateral_filter(
        self, d: i32, sigma_color: f32, sigma_space: f32,
    ) -> Result<Self, ImageErrors> {
        apply_op(self, BilateralFilter::new(d, sigma_color, sigma_space))
    }
    fn blend(mut self, source: &Self, src_alpha: f32) -> Result<Self, ImageErrors> {
        Blend::new(src_alpha).blend(source, &mut self)?;
        Ok(self)
    }
    fn box_blur(self, radius: usize) -> Result<Self, ImageErrors> {
        apply_op(self, crate::box_blur::BoxBlur::new(radius))
    }
    fn brighten(self, by: f32) -> Result<Self, ImageErrors> {
        apply_op(self, Brighten::new(by))
    }
    fn color_matrix(self, matrix: [[f32; 5]; 4]) -> Result<Self, ImageErrors> {
        apply_op(self, crate::color_matrix::ColorMatrix::new(matrix))
    }
    fn flip(self, direction: FlipDirection) -> Result<Self, ImageErrors> {
        apply_op(self, crate::flip::Flip::new(direction))
    }
    #[cfg(feature = "cms")]
    fn color_transform(
        self, target_profile: crate::color_transform::ColorProfiles,
    ) -> Result<Self, ImageErrors> {
        apply_op(
            self,
            crate::color_transform::ColorTransform::new(target_profile),
        )
    }
    fn convolve(self, weights: Vec<f32>, scale: f32) -> Result<Self, ImageErrors> {
        apply_op(self, crate::convolve::Convolve::try_new(weights, scale)?)
    }
    fn contrast(self, contrast: f32) -> Result<Self, ImageErrors> {
        apply_op(self, Contrast::new(contrast))
    }
    fn composite(
        mut self, source: &Self, method: CompositeMethod, position: (usize, usize),
    ) -> Result<Self, ImageErrors> {
        Composite::new(method, position).composite(source, &mut self)?;
        Ok(self)
    }
    fn composite_gravity(
        mut self, source: &Self, method: CompositeMethod, gravity: Gravity,
    ) -> Result<Self, ImageErrors> {
        Composite::new_gravity(method, gravity).composite(source, &mut self)?;
        Ok(self)
    }
    fn crop(self, width: usize, height: usize, x: usize, y: usize) -> Result<Self, ImageErrors> {
        apply_op(self, crate::crop::Crop::new(width, height, x, y))
    }
    fn exposure(self, exposure: f32, black: f32) -> Result<Self, ImageErrors> {
        apply_op(self, crate::exposure::Exposure::new(exposure, black))
    }
    #[cfg(feature = "fx")]
    fn fx<S: Into<String>>(self, expression: S) -> Result<Self, ImageErrors> {
        apply_op(self, crate::fx::Fx::new(expression))
    }
    fn gamma(self, value: f32) -> Result<Self, ImageErrors> {
        apply_op(self, crate::gamma::Gamma::new(value))
    }
    fn gaussian_blur(self, sigma: f32) -> Result<Self, ImageErrors> {
        apply_op(self, crate::blur::Blur::new(sigma))
    }
    fn hsv_adjust(self, hue: f32, saturation: f32, lightness: f32) -> Result<Self, ImageErrors> {
        apply_op(
            self,
            crate::hsv_adjust::HsvAdjust::new(hue, saturation, lightness),
        )
    }
    fn transfer_curve(
        self, transfer_function: TransferFunction, conversion_type: ConversionType,
    ) -> Result<Self, ImageErrors> {
        apply_op(self, TransferCurve::new(transfer_function, conversion_type))
    }
    fn invert(self) -> Result<Self, ImageErrors> {
        apply_op(self, crate::invert::Invert)
    }
    fn median_blur(self, radius: usize) -> Result<Self, ImageErrors> {
        apply_op(self, crate::median::MedianBlur::new(radius))
    }
    fn edge(self, radius: f64) -> Result<Self, ImageErrors> {
        apply_op(self, crate::edge::Edge::new(radius))
    }
    fn emboss(self, radius: f64, sigma: f64) -> Result<Self, ImageErrors> {
        apply_op(self, crate::edge::Emboss::new(radius, sigma))
    }
    fn equalize(self) -> Result<Self, ImageErrors> {
        apply_op(self, crate::equalize::Equalize::new())
    }
    fn despeckle(self) -> Result<Self, ImageErrors> {
        apply_op(self, crate::despeckle::Despeckle::new())
    }
    fn level(self, black: f64, white: f64, gamma: f64) -> Result<Self, ImageErrors> {
        apply_op(self, crate::level::Level::new(black, white, gamma))
    }
    fn auto_level(self) -> Result<Self, ImageErrors> {
        apply_op(self, crate::level::AutoLevel::new())
    }
    fn bilateral_blur(self, width: usize, height: usize) -> Result<Self, ImageErrors> {
        apply_op(self, crate::bilateral_blur::BilateralBlur::new(width, height))
    }
    fn roll(self, x: i64, y: i64) -> Result<Self, ImageErrors> {
        apply_op(self, crate::roll::Roll::new(x, y))
    }
    fn splice(
        self, width: usize, height: usize, x: usize, y: usize, color: [f32; 4],
    ) -> Result<Self, ImageErrors> {
        apply_op(self, crate::splice::Splice::new(width, height, x, y).with_color(color))
    }
    fn chop(self, width: usize, height: usize, x: usize, y: usize) -> Result<Self, ImageErrors> {
        apply_op(self, crate::splice::Chop::new(width, height, x, y))
    }
    fn mirror(self, mode: MirrorMode) -> Result<Self, ImageErrors> {
        apply_op(self, crate::mirror::Mirror::new(mode))
    }
    fn premultiply_alpha(self, to: AlphaState) -> Result<Self, ImageErrors> {
        apply_op(self, crate::premul_alpha::PremultiplyAlpha::new(to))
    }
    fn resize(self, dims: ResizeDimensions, method: ResizeMethod) -> Result<Self, ImageErrors> {
        apply_op(self, crate::resize::Resize::new(dims, method))
    }
    fn rotate(self, angle: f32, bg_color: f32) -> Result<Self, ImageErrors> {
        apply_op(
            self,
            crate::rotate::Rotate::new_with_bg_color(angle, bg_color),
        )
    }
    fn scharr(self) -> Result<Self, ImageErrors> {
        apply_op(self, crate::scharr::Scharr::new())
    }
    fn sharpen(self, sigma: f32, threshold: u16, percentage: u8) -> Result<Self, ImageErrors> {
        apply_op(
            self,
            crate::sharpen::Sharpen::new(sigma, threshold, percentage),
        )
    }
    fn spatial(self, radius: usize, operation: SpatialOperations) -> Result<Self, ImageErrors> {
        apply_op(self, crate::spatial::SpatialOps::new(radius, operation))
    }
    fn stretch_contrast(self, lower: f32, upper: f32) -> Result<Self, ImageErrors> {
        apply_op(
            self,
            crate::stretch_contrast::StretchContrast::new(lower, upper),
        )
    }
    fn threshold(self, threshold: f32, method: ThresholdMethod) -> Result<Self, ImageErrors> {
        apply_op(self, crate::threshold::Threshold::new(threshold, method))
    }
    fn transpose(self) -> Result<Self, ImageErrors> {
        apply_op(self, crate::transpose::Transpose::new())
    }
    fn sobel(self) -> Result<Self, ImageErrors> {
        apply_op(self, crate::sobel::Sobel::new())
    }
    fn append(self, images: &[Self], direction: AppendDirection) -> Result<Self, ImageErrors> {
        let mut stack = vec![self];
        stack.extend_from_slice(images);
        apply_stack(stack, Append::new(direction))
    }
    fn smush(
        self, images: &[Self], direction: SmushDirection, offset: i32,
    ) -> Result<Self, ImageErrors> {
        let mut stack = vec![self];
        stack.extend_from_slice(images);
        apply_stack(stack, Smush::new(direction, offset))
    }
    fn hald_clut(self, clut: &Self) -> Result<Self, ImageErrors> {
        apply_stack(vec![self, clut.clone()], HaldClut::new())
    }
    #[cfg(feature = "cms")]
    fn icc_transform(self, icc: Vec<u8>) -> Result<Self, ImageErrors> {
        apply_op(self, crate::color_transform::IccTransform::new(icc)?)
    }
    fn pad(self, pad: Pad) -> Result<Self, ImageErrors> {
        apply_op(self, pad)
    }
    fn trim(self, fuzz: f32) -> Result<Self, ImageErrors> {
        apply_op(self, crate::trim::Trim::new(fuzz))
    }
    #[cfg(feature = "draw")]
    fn draw(self, shape: crate::draw::Shape, style: crate::draw::Style) -> Result<Self, ImageErrors> {
        apply_op(self, crate::draw::Draw::new(shape, style))
    }
    #[cfg(feature = "draw")]
    fn flood_fill(
        self, position: (i64, i64), paint: crate::draw::Paint, fuzz: f32,
    ) -> Result<Self, ImageErrors> {
        apply_op(self, crate::draw::FloodFill::new(position, paint).with_fuzz(fuzz))
    }
    #[cfg(feature = "draw")]
    fn replace_color(
        self, color: [f32; 4], paint: crate::draw::Paint, fuzz: f32,
    ) -> Result<Self, ImageErrors> {
        apply_op(self, crate::draw::ReplaceColor::new(color, paint).with_fuzz(fuzz))
    }
    #[cfg(feature = "text")]
    fn draw_text(
        self, text: &str, position: (f64, f64), look: crate::draw::text::TextStyle,
        style: crate::draw::Style,
    ) -> Result<Self, ImageErrors> {
        apply_op(self, crate::draw::text::DrawText::new(text, position, look).with_style(style))
    }
    #[cfg(feature = "text")]
    fn draw_mvg(self, drawing: &str) -> Result<Self, ImageErrors> {
        apply_op(self, crate::draw::mvg::Mvg::new(drawing))
    }
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;
    use zune_core::colorspace::ColorSpace;
    use zune_image::errors::ImageErrors;
    use zune_image::image::Image;
    use zune_image::metadata::AlphaState;

    use super::FilterExt;
    use crate::affine::AffineTransform;
    use crate::append::AppendDirection;
    use crate::pad::{Pad, PadMethod};
    use crate::smush::SmushDirection;
    use crate::composite::{CompositeMethod, Gravity};
    use crate::flip::FlipDirection;
    use crate::mirror::MirrorMode;
    use crate::resize::{ResizeDimensions, ResizeMethod};
    use crate::spatial_ops::SpatialOperations;
    use crate::threshold::ThresholdMethod;
    use crate::transfer_curve::{ConversionType, TransferFunction};

    fn image() -> Image {
        Image::from_fn::<u8, _>(32, 24, ColorSpace::RGBA, |y, x, pix| {
            pix[0] = (x * 7) as u8;
            pix[1] = (y * 9) as u8;
            pix[2] = ((x + y) * 3) as u8;
            pix[3] = 255;
        })
    }

    /// Every `FilterExt` method runs, so a broken wrapper fails here.
    #[test]
    fn every_filter_runs() -> Result<(), ImageErrors> {
        let patch = || Image::fill(9_u8, ColorSpace::RGBA, 4, 4);
        let img = image()
            .blend(&image(), 0.3)?
            .composite(&patch(), CompositeMethod::Over, (3, 3))?
            .composite_gravity(&patch(), CompositeMethod::Over, Gravity::Center)?
            .affine_transform(AffineTransform::rotation(10.0))?
            .bilateral_filter(5, 25.0, 25.0)?
            .box_blur(3)?
            .brighten(0.05)?
            .color_matrix([
                [1.0, 0.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 0.0, 1.0, 0.0],
            ])?
            .flip(FlipDirection::Horizontal)?
            .convolve(vec![1.0 / 9.0; 9], 1.0)?
            .contrast(10.0)?
            .crop(20, 16, 2, 2)?
            .exposure(0.5, 0.0)?
            .gamma(1.2)?
            .gaussian_blur(1.5)?
            .hsv_adjust(10.0, 1.1, 1.0)?
            .transfer_curve(TransferFunction::Srgb, ConversionType::GammaToLinear)?
            .transfer_curve(TransferFunction::Srgb, ConversionType::LinearToGamma)?
            .invert()?
            .median_blur(1)?
            .edge(1.0)?
            .emboss(1.0, 1.0)?
            .equalize()?
            .despeckle()?
            .level(0.1, 0.9, 1.2)?
            .auto_level()?
            .bilateral_blur(3, 3)?
            .roll(3, -2)?
            .splice(2, 1, 1, 1, [1.0, 0.0, 0.0, 1.0])?
            .chop(2, 1, 1, 1)?
            .mirror(MirrorMode::North)?
            .premultiply_alpha(AlphaState::PreMultiplied)?
            .premultiply_alpha(AlphaState::NonPreMultiplied)?
            .resize(ResizeDimensions::Exact(16, 12), ResizeMethod::Bilinear)?
            .rotate(90.0, 0.0)?
            .sharpen(1.0, 0, 50)?
            .spatial(1, SpatialOperations::Mean)?
            .stretch_contrast(0.1, 0.9)?
            .threshold(128.0, ThresholdMethod::Binary)?
            .transpose()?
            .sobel()?
            .scharr()?
            .pad(Pad::new(2, 3, PadMethod::Constant))?
            .trim(0.0)?
            .append(&[image()], AppendDirection::Horizontal)?
            .smush(&[image()], SmushDirection::Vertical, 4)?
            .hald_clut(&Image::fill(9_u8, ColorSpace::RGB, 1, 1))?;
        #[cfg(feature = "cms")]
        let img = img
            .icc_transform(moxcms::ColorProfile::new_display_p3().encode().unwrap())?;
        #[cfg(feature = "cms")]
        let img = img.color_transform(crate::color_transform::ColorProfiles::sRGB)?;
        #[cfg(feature = "fx")]
        let img = img.fx("r")?;
        #[cfg(feature = "exif")]
        let img = img.auto_orient()?;

        let (w, h) = img.dimensions();
        assert!(w > 0 && h > 0);
        Ok(())
    }

    #[test]
    fn spatial_and_scharr_keep_dimensions() -> Result<(), ImageErrors> {
        let img = image()
            .spatial(2, SpatialOperations::Maximum)?
            .scharr()?;
        assert_eq!(img.dimensions(), (32, 24));
        Ok(())
    }

    #[test]
    fn affine_transform_grows_canvas_and_rejects_singular() {
        let img = image()
            .affine_transform(AffineTransform::scale(2.0, 2.0))
            .unwrap();
        assert_eq!(img.dimensions(), (64, 48));

        assert!(image()
            .affine_transform(AffineTransform::scale(0.0, 1.0))
            .is_err());
    }

    /// RGBA pixel at `(x, y)` of an 8-bit image.
    fn pixel(img: &Image, x: usize, y: usize) -> [u8; 4] {
        let (w, _) = img.dimensions();
        let data = &img.flatten_to_u8()[0];
        let i = (y * w + x) * 4;
        [data[i], data[i + 1], data[i + 2], data[i + 3]]
    }

    #[test]
    fn blend_mixes_by_source_alpha() -> Result<(), ImageErrors> {
        let black = || Image::fill(0_u8, ColorSpace::RGBA, 8, 8);
        let white = || Image::fill(255_u8, ColorSpace::RGBA, 8, 8);

        assert_eq!(pixel(&black().blend(&white(), 0.0)?, 3, 3)[0], 0);
        assert_eq!(pixel(&black().blend(&white(), 1.0)?, 3, 3)[0], 255);
        let half = pixel(&black().blend(&white(), 0.5)?, 3, 3)[0];
        assert!((127..=128).contains(&half), "got {half}");
        Ok(())
    }

    #[test]
    fn blend_rejects_mismatched_images() {
        let a = Image::fill(0_u8, ColorSpace::RGBA, 8, 8);
        let b = Image::fill(0_u8, ColorSpace::RGBA, 4, 4);
        assert!(a.blend(&b, 0.5).is_err());

        let a = Image::fill(0_u8, ColorSpace::RGBA, 8, 8);
        let b = Image::fill(0_u8, ColorSpace::RGB, 8, 8);
        assert!(a.blend(&b, 0.5).is_err());

        let a = Image::fill(0_u8, ColorSpace::RGBA, 8, 8);
        let b = Image::fill(0_u8, ColorSpace::RGBA, 8, 8);
        assert!(a.blend(&b, f32::NAN).is_err());
    }

    #[test]
    fn composite_places_source_at_position() -> Result<(), ImageErrors> {
        let background = Image::fill(0_u8, ColorSpace::RGBA, 32, 24);
        let patch = Image::fill(255_u8, ColorSpace::RGBA, 4, 4);

        let out = background.composite(&patch, CompositeMethod::Over, (10, 5))?;
        assert_eq!(out.dimensions(), (32, 24));
        assert_eq!(pixel(&out, 10, 5), [255; 4]);
        assert_eq!(pixel(&out, 13, 8), [255; 4]);
        assert_eq!(pixel(&out, 14, 8)[0], 0);
        assert_eq!(pixel(&out, 9, 5)[0], 0);
        Ok(())
    }

    #[test]
    fn composite_clips_at_the_edge() -> Result<(), ImageErrors> {
        let background = Image::fill(0_u8, ColorSpace::RGBA, 32, 24);
        let patch = Image::fill(255_u8, ColorSpace::RGBA, 8, 8);

        let out = background.composite(&patch, CompositeMethod::Over, (28, 20))?;
        assert_eq!(out.dimensions(), (32, 24));
        assert_eq!(pixel(&out, 31, 23), [255; 4]);
        assert_eq!(pixel(&out, 27, 19)[0], 0);
        Ok(())
    }

    #[test]
    fn composite_gravity_positions() -> Result<(), ImageErrors> {
        let background = || Image::fill(0_u8, ColorSpace::RGBA, 32, 24);
        let patch = || Image::fill(255_u8, ColorSpace::RGBA, 4, 4);

        // center: (32/2 - 4/2, 24/2 - 4/2) = (14, 10)
        let out =
            background().composite_gravity(&patch(), CompositeMethod::Over, Gravity::Center)?;
        assert_eq!(pixel(&out, 14, 10)[0], 255);
        assert_eq!(pixel(&out, 13, 10)[0], 0);

        let out =
            background().composite_gravity(&patch(), CompositeMethod::Over, Gravity::BottomRight)?;
        assert_eq!(pixel(&out, 31, 23)[0], 255);
        assert_eq!(pixel(&out, 27, 19)[0], 0);
        Ok(())
    }

    #[test]
    fn composite_rejects_mismatched_colorspace() {
        let background = Image::fill(0_u8, ColorSpace::RGBA, 32, 24);
        let patch = Image::fill(255_u8, ColorSpace::RGB, 4, 4);
        assert!(background.composite(&patch, CompositeMethod::Over, (0, 0)).is_err());
    }

    #[test]
    fn composite_borrows_source_and_matches_stack_path() -> Result<(), ImageErrors> {
        use zune_image::traits::OperationsTrait;

        use crate::composite::Composite;

        let background = || image();
        let logo = Image::fill(40_u8, ColorSpace::RGBA, 6, 5);

        // the same borrowed source, used twice
        let a = background().composite(&logo, CompositeMethod::Multiply, (7, 3))?;
        let b = background().composite(&logo, CompositeMethod::Multiply, (7, 3))?;

        let mut stack = vec![background(), logo.clone()];
        Composite::new(CompositeMethod::Multiply, (7, 3)).execute_multiple(&mut stack)?;

        assert_eq!(a.flatten_to_u8(), b.flatten_to_u8());
        assert_eq!(a.flatten_to_u8(), stack[0].flatten_to_u8());
        assert_eq!(logo.dimensions(), (6, 5));
        Ok(())
    }

    #[test]
    fn blend_borrows_source_and_matches_stack_path() -> Result<(), ImageErrors> {
        use zune_image::traits::OperationsTrait;

        use crate::blend::Blend;

        let overlay = Image::fill(200_u8, ColorSpace::RGBA, 32, 24);

        // the same borrowed source, used twice
        let a = image().blend(&overlay, 0.4)?;
        let b = image().blend(&overlay, 0.4)?;

        let mut stack = vec![image(), overlay.clone()];
        Blend::new(0.4).execute_multiple(&mut stack)?;

        assert_eq!(a.flatten_to_u8(), b.flatten_to_u8());
        assert_eq!(a.flatten_to_u8(), stack[0].flatten_to_u8());
        Ok(())
    }

    #[test]
    fn failed_blend_leaves_stack_untouched() {
        use zune_image::traits::OperationsTrait;

        use crate::blend::Blend;

        let mut stack = vec![image(), Image::fill(0_u8, ColorSpace::RGBA, 4, 4)];
        assert!(Blend::new(0.5).execute_multiple(&mut stack).is_err());
        assert_eq!(stack.len(), 2);
    }
}
