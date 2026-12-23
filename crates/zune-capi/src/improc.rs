use std::ffi::{c_char, c_float};
use std::ptr;

use zune_core::bit_depth::BitDepth;
use zune_image::core_filters::colorspace::ColorspaceConv;
use zune_image::core_filters::depth::Depth;
use zune_image::errors::ImageErrors;
use zune_image::metadata::AlphaState;
use zune_image::traits::OperationsTrait;
use zune_imageprocs::affine::AffineTransform;
use zune_imageprocs::append::Append;
use zune_imageprocs::auto_orient::AutoOrient;
use zune_imageprocs::average::AverageSequence;
use zune_imageprocs::bilateral_blur::BilateralBlur;
use zune_imageprocs::bilateral_filter::BilateralFilter;
use zune_imageprocs::blend::Blend;
use zune_imageprocs::blur::Blur;
use zune_imageprocs::box_blur::BoxBlur;
use zune_imageprocs::brighten::Brighten;
use zune_imageprocs::color_matrix::ColorMatrix;
use zune_imageprocs::color_transform::{ColorTransform, IccTransform};
use zune_imageprocs::composite::Composite;
use zune_imageprocs::contrast::Contrast;
use zune_imageprocs::convolve::Convolve;
use zune_imageprocs::crop::Crop;
use zune_imageprocs::despeckle::Despeckle;
use zune_imageprocs::edge::{Edge, Emboss};
use zune_imageprocs::equalize::Equalize;
use zune_imageprocs::exposure::Exposure;
use zune_imageprocs::flip::{Flip, FlipDirection};
use zune_imageprocs::fx::Fx;
use zune_imageprocs::gamma::Gamma;
use zune_imageprocs::hald_clut::HaldClut;
use zune_imageprocs::hsv_adjust::HsvAdjust;
use zune_imageprocs::invert::Invert;
use zune_imageprocs::level::{AutoLevel, Level};
use zune_imageprocs::median::MedianBlur;
use zune_imageprocs::mirror::Mirror;
use zune_imageprocs::pad::Pad;
use zune_imageprocs::premul_alpha::PremultiplyAlpha;
use zune_imageprocs::resize::Resize;
use zune_imageprocs::roll::Roll;
use zune_imageprocs::rotate::Rotate;
use zune_imageprocs::scharr::Scharr;
use zune_imageprocs::sharpen::Sharpen;
use zune_imageprocs::smush::Smush;
use zune_imageprocs::sobel::Sobel;
use zune_imageprocs::spatial::SpatialOps;
use zune_imageprocs::splice::{Chop, Splice};
use zune_imageprocs::stretch_contrast::StretchContrast;
use zune_imageprocs::threshold::Threshold;
use zune_imageprocs::transfer_curve::TransferCurve;
use zune_imageprocs::transpose::Transpose;
use zune_imageprocs::trim::Trim;

use crate::enums::{
    ZColorProfile, ZCompositeMethod, ZFlipDirection, ZGravity, ZImageColorspace, ZImageDepth,
    ZJoinDirection, ZMirrorMode, ZPadMethod, ZResizeFit, ZResizeMethod, ZSpatialOperation,
    ZThresholdMethod, ZTransferDirection, ZTransferFunction
};
use crate::errno::{ZStatus, ZStatusType};
use crate::structs::ZAffine;
use crate::utils::{guard, image_list, image_mut, image_ref, slice, string, Failure};
use crate::ZImage;

/// Run an operation on an image. It is checked first that it supports the image, and only
/// the channels of the image's mask change
fn exec_imgproc<T>(image: *mut ZImage, filter: T, status: *mut ZStatus)
where
    T: OperationsTrait
{
    guard(status, || Ok(filter.execute(image_mut(image)?)?));
}

/// Run an operation that needs a stack of images, returning the one it leaves
fn exec_multiple<T>(filter: &T, mut images: Vec<ZImage>) -> Result<ZImage, Failure>
where
    T: OperationsTrait
{
    filter.execute_multiple(&mut images)?;
    images
        .pop()
        .ok_or_else(|| ImageErrors::GenericStr("The operation left no image").into())
}

/// An RGBA color given as four floats, black if it is null
fn color(rgba: *const c_float) -> [f32; 4] {
    if rgba.is_null() {
        return [0.0, 0.0, 0.0, 1.0];
    }
    unsafe { *rgba.cast::<[f32; 4]>() }
}

/// Adjust the contrast of an image in place
///
/// \param image: Non-null image
/// \param contrast: Amount to adjust contrast by
/// \param status: Reports whether image operation was successful, should not be null
///
/// if `image` is null, nothing happens
///
#[no_mangle]
pub extern "C" fn zil_imgproc_adjust_contrast(
    image: *mut ZImage, contrast: c_float, status: *mut ZStatus
) {
    let filter = Contrast::new(contrast);
    exec_imgproc(image, filter, status);
}

/// Auto orient image based on exif tag
///
/// \param image: Non null image struct
/// \param status: Non null status reference
///
/// This is a no op in case image doesn't have an exif orientation flag
#[no_mangle]
pub extern "C" fn zil_imgproc_auto_orient(image: *mut ZImage, status: *mut ZStatus) {
    exec_imgproc(image, AutoOrient, status)
}

/// Apply a bilateral filter to an image
///
///\param d: Diameter of each pixel neighborhood that is used during filtering. If it is non-positive, it is computed from sigma_space.
///
///\param sigma_color: Filter sigma in the color space.
///  A larger value of the parameter means that farther colors within the pixel neighborhood (see sigmaSpace)
///  will be mixed together, resulting in larger areas of semi-equal color.
///
///\param sigma_space: Filter sigma in the coordinate space.
///  A larger value of the parameter means that farther pixels will influence each other as
///   long as their colors are close enough (see sigma_color ).
///   When d>0, it specifies the neighborhood size regardless of sigma_space. Otherwise, d is proportional to sigma_space.
#[no_mangle]
pub extern "C" fn zil_imgproc_bilateral_filter(
    image: *mut ZImage, d: i32, sigma_color: f32, sigma_space: f32, status: *mut ZStatus
) {
    exec_imgproc(
        image,
        BilateralFilter::new(d, sigma_color, sigma_space),
        status
    );
}


/// Adjust image exposure
///
/// Formula used is
///
/// \code
/// pix = clamp((pix - black) * exposure)
/// \endcode
///  
/// where `pix` is the current image pixel
///
/// \param image: Non null image
///
/// \param exposure: Amount to adjust by
///
/// \param black_point: Amount to subtract from each pixel before converting,
///
/// \param status: Image status
///
#[no_mangle]
pub extern "C" fn zil_imgproc_exposure(
    image: *mut ZImage, exposure: f32, black_point: f32, status: *mut ZStatus
) {
    let filter = Exposure::new(exposure, black_point);
    exec_imgproc(image, filter, status)
}

/// Change image bit depth of the image
///
/// On successful execution, image depth will be the specified one by the `to` parameter
///
/// /param image: Non-null image struct
/// /param to: Depth to convert this image into
/// /param status: Image operation status, after execution query this to determine if execution
/// was successful
#[no_mangle]
pub extern "C" fn zil_imgproc_change_depth(
    image: *mut ZImage, to: ZImageDepth, status: *mut ZStatus
) {
    guard(status, || {
        let depth = to.to_depth();
        if depth == BitDepth::Unknown {
            return Err(ImageErrors::GenericStr("Cannot convert to an unknown depth").into());
        }
        Ok(Depth::new(depth).execute(image_mut(image)?)?)
    });
}

/// Change image colorspace to a different one
///
/// On successful execution, image colorspace will be the one specified by the `to` parameter
///
/// \param image: Non-null image struct
/// \param to: New colorspace for the image
/// \param status: Result of image operation, query this to see if operation was successful
#[no_mangle]
pub extern "C" fn zil_imgproc_convert_colorspace(
    image: *mut ZImage, to: ZImageColorspace, status: *mut ZStatus
) {
    guard(status, || {
        let colorspace = to.to_colorspace();
        if colorspace.num_components() == 0 {
            return Err(ImageErrors::GenericStr("Cannot convert to this colorspace").into());
        }
        Ok(ColorspaceConv::new(colorspace).execute(image_mut(image)?)?)
    });
}

/// Crop an image, creating a smaller image from a bigger image
///
///
/// Origin (0,0) is from top left
///
/// \param image: Image to be cropped
/// \param new_width: New width of expected image
/// \param new_height: New height of expected image
/// \param x: How far from x origin the new image should be
/// \param y: How far from the y origin the new image should be
///
/// \param status: Image operation reporter
///
#[no_mangle]
pub extern "C" fn zil_imgproc_crop(
    image: *mut ZImage, new_width: usize, new_height: usize, x: usize, y: usize,
    status: *mut ZStatus
) {
    let filter = Crop::new(new_width, new_height, x, y);
    exec_imgproc(image, filter, status)
}

/// Flip an image by reflecting pixels on its x-axis
///
/// \code
/// old image     new image
/// ┌─────────┐   ┌──────────┐
/// │a b c d e│   │j i h g f │
/// │f g h i j│   │e d c b a │
/// └─────────┘   └──────────┘
/// \endcode
///
/// \param image: Image to flip
/// \param status: Image execution reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_flip_mirror_x_axis(image: *mut ZImage, status: *mut ZStatus) {
    exec_imgproc(image, Flip::new(FlipDirection::Rotate180), status)
}

/// Flop an image by reflecting pixels on its y-axis
///
/// \code
/// old image     new image
/// ┌─────────┐   ┌──────────┐
/// │a b c d e│   │e d b c a │
/// │f g h i j│   │j i h g f │
/// └─────────┘   └──────────┘
///
/// \endcode
///
/// \param image: Image to flop
/// \param status: Image execution reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_flip_horizontal(image: *mut ZImage, status: *mut ZStatus) {
    exec_imgproc(image, Flip::new(FlipDirection::Horizontal), status)
}

/// Gamma adjust an image
///
/// Formula used is
///
/// \code
/// max_value = maximum byte value
/// gamma_value =  passed gamma value
/// pixel = pixel.powf(gamma_value)/max_value;
///
/// \endcode
///
/// \param image: Image to apply gamma correction to
/// \param gamma: Gamma value
/// \param status: Image operations reporter
///
#[no_mangle]
pub extern "C" fn zil_imgproc_gamma(image: *mut ZImage, gamma: f32, status: *mut ZStatus) {
    exec_imgproc(image, Gamma::new(gamma), status)
}

/// Invert image pixels
///
/// Formula
///
/// \code
/// max_value -> maximum value of an image depth
///
/// pixel = max_value-pixel
///
/// \endcode
///
#[no_mangle]
pub extern "C" fn zil_imgproc_invert(image: *mut ZImage, status: *mut ZStatus) {
    exec_imgproc(image, Invert, status)
}

/// Brighten an image
///
/// This increases or reduces an image pixels by a specific value `value`
///
/// Formula
///
/// \code
/// pixel = pixel+value
/// \endcode
///
/// \param image: Mutable image, should not be null
/// \param value: Value to be added to image, should be between -1 and 1 where -1 is total darkness and 1 is total brightness
/// \param status: Image status recorder
#[no_mangle]
pub extern "C" fn zil_imgproc_brighten(image: *mut ZImage, value: f32, status: *mut ZStatus) {
    exec_imgproc(image, Brighten::new(value), status)
}

/// Perform a gaussian blur on an image
///
/// \param sigma: How much to blur by, a greater value leads to more pronounced blurs
///
#[no_mangle]
pub extern "C" fn zil_imgproc_gaussian_blur(image: *mut ZImage, sigma: f32, status: *mut ZStatus) {
    exec_imgproc(image, Blur::new(sigma), status)
}

/// Linearly stretch the contrast of an image  in place, sending lower
/// values to `lower` and higher values  to `higher`
///
/// \param lower: Lower value, for which any pixel less than this will be clamped
/// to this
///
/// \param higher: Higher value, for which any pixel greater than this will be clamped
/// to this
#[no_mangle]
pub extern "C" fn zil_imgproc_stretch_contrast(
    image: *mut ZImage, lower: f32, higher: f32, status: *mut ZStatus
) {
    exec_imgproc(image, StretchContrast::new(lower, higher), status)
}

/// Transpose an image
///
/// This mirrors the image along the image top left to bottom-right
/// diagonal
///
/// Done by swapping X and Y indices of the array representation
#[no_mangle]
pub extern "C" fn zil_imgproc_transpose(image: *mut ZImage, status: *mut ZStatus) {
    exec_imgproc(image, Transpose::new(), status)
}

/// Carry out a sobel operator
///
/// This operation calculates the gradient of the image,
/// which represents how quickly pixel values change from
/// one point to another in both the horizontal and vertical directions.
/// The magnitude and direction of the gradient can be used to detect edges in an image.
///
/// The matrix for sobel is
///
/// Gx matrix
/// \code
///   -1, 0, 1,
///   -2, 0, 2,
///   -1, 0, 1
/// \endcode
/// Gy matrix
/// \code
/// -1,-2,-1,
///  0, 0, 0,
///  1, 2, 1
/// \endcode
///
/// The window is a 3x3 window.
#[no_mangle]
pub extern "C" fn zil_imgproc_sobel(image: *mut ZImage, status: *mut ZStatus) {
    exec_imgproc(image, Sobel::new(), status)
}

/// Carry out scharr operations
/// The matrix for scharr is
///
/// Gx matrix
/// \code
///   -3, 0,  3,
///  -10, 0, 10,
///   -3, 0,  3
/// \endcode
/// Gy matrix
/// \code
/// -3,-10,-3,
///  0,  0, 0,
///  3, 10, 3
/// \endcode
///
/// The window is a 3x3 window.
#[no_mangle]
pub extern "C" fn zil_imgproc_scharr(image: *mut ZImage, status: *mut ZStatus) {
    exec_imgproc(image, Scharr::new(), status)
}

/// Carry out a median blur operation on the image
///
/// Applies a median filter of given dimensions to an image. Each output pixel is the median
/// of the pixels in a `(2 * radius + 1) * (2 * radius + 1)` kernel of pixels in the input image.
///
///
/// \param radius: The radius of the window
#[no_mangle]
pub extern "C" fn zil_imgproc_median_blur(image: *mut ZImage, radius: usize, status: *mut ZStatus) {
    exec_imgproc(image, MedianBlur::new(radius), status)
}

/// Resize an image to exactly a width and height
///
/// \param image: Non-null image
/// \param width: The new width
/// \param height: The new height
/// \param method: The resampling filter
/// \param status: Image operation reporter
///
/// See `zil_imgproc_resize_fit` to keep the aspect ratio
#[no_mangle]
pub extern "C" fn zil_imgproc_resize(
    image: *mut ZImage, width: usize, height: usize, method: ZResizeMethod, status: *mut ZStatus
) {
    zil_imgproc_resize_fit(image, width, height, ZResizeFit::ZilFitExact, method, status);
}

/// Resize an image, with a choice of how it fits the width and height
///
/// \param image: Non-null image
/// \param width: The width of the box to fit, or what `fit` says it is
/// \param height: The height of the box to fit, or what `fit` says it is
/// \param fit: How the image fits the box, e.g. `ZilFitShrink` for thumbnails
/// \param method: The resampling filter
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_resize_fit(
    image: *mut ZImage, width: usize, height: usize, fit: ZResizeFit, method: ZResizeMethod,
    status: *mut ZStatus
) {
    exec_imgproc(
        image,
        Resize::new(fit.to_dimensions(width, height), method.to_method()),
        status
    );
}

/// Rotate an image clockwise
///
/// Multiples of 90 degrees are exact. For others the canvas grows to hold the rotated image
///
/// \param image: Non-null image
/// \param angle: The angle in degrees
/// \param background: The color of the uncovered corners, 4 floats (red, green, blue, alpha)
/// from 0.0 to 1.0. Null for black
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_rotate(
    image: *mut ZImage, angle: f32, background: *const c_float, status: *mut ZStatus
) {
    let filter = Rotate::new(angle).with_background_rgba(color(background));
    exec_imgproc(image, filter, status);
}

/// Flip an image left to right, top to bottom, or both
#[no_mangle]
pub extern "C" fn zil_imgproc_flip(
    image: *mut ZImage, direction: ZFlipDirection, status: *mut ZStatus
) {
    exec_imgproc(image, Flip::new(direction.to_flip()), status);
}

/// Reflect one half of an image onto the other
///
/// \param mode: The half to keep
#[no_mangle]
pub extern "C" fn zil_imgproc_mirror(image: *mut ZImage, mode: ZMirrorMode, status: *mut ZStatus) {
    exec_imgproc(image, Mirror::new(mode.to_mirror()), status);
}

/// Add a border to an image
///
/// \param image: Non-null image
/// \param left: Pixels to add on the left
/// \param top: Pixels to add at the top
/// \param right: Pixels to add on the right
/// \param bottom: Pixels to add at the bottom
/// \param method: What to fill the border with
/// \param fill: The color for `ZilPadConstant`, 4 floats (red, green, blue, alpha) from 0.0 to
/// 1.0. Null for black
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_pad(
    image: *mut ZImage, left: usize, top: usize, right: usize, bottom: usize, method: ZPadMethod,
    fill: *const c_float, status: *mut ZStatus
) {
    let filter =
        Pad::new_sides(left, top, right, bottom, method.to_pad()).with_fill_rgba(color(fill));
    exec_imgproc(image, filter, status);
}

/// Cut away a border that has the color of the top left pixel
///
/// \param fuzz: How different a color can be and still be cut away, 0.0 to 1.0
#[no_mangle]
pub extern "C" fn zil_imgproc_trim(image: *mut ZImage, fuzz: f32, status: *mut ZStatus) {
    exec_imgproc(image, Trim::new(fuzz), status);
}

/// Rotate, scale, shear or move an image. The canvas grows to hold the result
///
/// \param transform: The transform, see `zil_affine_rotation` and the functions like it
#[no_mangle]
pub extern "C" fn zil_imgproc_affine(
    image: *mut ZImage, transform: ZAffine, status: *mut ZStatus
) {
    exec_imgproc(image, AffineTransform::from(transform), status);
}

/// Blur with the average of a `(2 * radius + 1)` square
#[no_mangle]
pub extern "C" fn zil_imgproc_box_blur(image: *mut ZImage, radius: usize, status: *mut ZStatus) {
    exec_imgproc(image, BoxBlur::new(radius), status);
}

/// Sharpen with an unsharp mask
///
/// \param sigma: The size of the details to sharpen, as for `zil_imgproc_gaussian_blur`
/// \param threshold: Differences smaller than this are left alone, in the image's sample range
/// \param percentage: The strength
#[no_mangle]
pub extern "C" fn zil_imgproc_sharpen(
    image: *mut ZImage, sigma: f32, threshold: u16, percentage: u8, status: *mut ZStatus
) {
    exec_imgproc(image, Sharpen::new(sigma, threshold, percentage), status);
}

/// Convolve an image with a kernel
///
/// \param weights: The kernel, row by row
/// \param length: The number of weights: 9 (3x3), 25 (5x5) or 49 (7x7)
/// \param scale: Results are multiplied by this, e.g. 1 / (the sum of the weights)
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_convolve(
    image: *mut ZImage, weights: *const c_float, length: usize, scale: f32, status: *mut ZStatus
) {
    guard(status, || {
        let weights = slice(weights, length, "The array of weights")?.to_vec();
        Ok(Convolve::try_new(weights, scale)?.execute(image_mut(image)?)?)
    });
}

/// Replace each pixel with a statistic of the `(2 * radius + 1)` square around it
#[no_mangle]
pub extern "C" fn zil_imgproc_spatial(
    image: *mut ZImage, radius: usize, operation: ZSpatialOperation, status: *mut ZStatus
) {
    exec_imgproc(image, SpatialOps::new(radius, operation.to_spatial()), status);
}

/// Compare every sample with a threshold
///
/// \param threshold: In the image's sample range: 0-255, 0-65535 or 0.0-1.0
/// \param method: What to do with samples above and below it
#[no_mangle]
pub extern "C" fn zil_imgproc_threshold(
    image: *mut ZImage, threshold: f32, method: ZThresholdMethod, status: *mut ZStatus
) {
    exec_imgproc(image, Threshold::new(threshold, method.to_threshold()), status);
}

/// Adjust the hue, saturation and lightness
///
/// \param hue: Degrees to rotate the hue by, 0.0 for no change
/// \param saturation: A multiplier, 1.0 for no change
/// \param lightness: A multiplier, 1.0 for no change
#[no_mangle]
pub extern "C" fn zil_imgproc_hsv_adjust(
    image: *mut ZImage, hue: f32, saturation: f32, lightness: f32, status: *mut ZStatus
) {
    exec_imgproc(image, HsvAdjust::new(hue, saturation, lightness), status);
}

/// Transform the colors with a matrix
///
/// \param matrix: 4 rows (red, green, blue, alpha out) of 5 columns (red, green, blue, alpha
/// in, and an offset), 20 floats row by row. Samples are 0.0 to 1.0
#[no_mangle]
pub extern "C" fn zil_imgproc_color_matrix(
    image: *mut ZImage, matrix: *const c_float, status: *mut ZStatus
) {
    guard(status, || {
        let values = slice(matrix, 20, "The matrix")?;
        let mut matrix = [[0.0; 5]; 4];
        for (row, values) in matrix.iter_mut().zip(values.chunks_exact(5)) {
            row.copy_from_slice(values);
        }
        Ok(ColorMatrix::new(matrix).execute(image_mut(image)?)?)
    });
}

/// Convert between gamma-encoded samples and linear light
#[no_mangle]
pub extern "C" fn zil_imgproc_transfer_curve(
    image: *mut ZImage, function: ZTransferFunction, direction: ZTransferDirection,
    status: *mut ZStatus
) {
    exec_imgproc(
        image,
        TransferCurve::new(function.to_transfer(), direction.to_conversion()),
        status
    );
}

/// Multiply the color channels by alpha, does nothing to images without alpha
#[no_mangle]
pub extern "C" fn zil_imgproc_premultiply_alpha(image: *mut ZImage, status: *mut ZStatus) {
    exec_imgproc(image, PremultiplyAlpha::new(AlphaState::PreMultiplied), status);
}

/// Divide the color channels by alpha, does nothing to images without alpha
#[no_mangle]
pub extern "C" fn zil_imgproc_unpremultiply_alpha(image: *mut ZImage, status: *mut ZStatus) {
    exec_imgproc(image, PremultiplyAlpha::new(AlphaState::NonPreMultiplied), status);
}

/// Convert an image from its embedded ICC profile (or sRGB if it has none) to a built-in
/// one, which is then embedded
#[no_mangle]
pub extern "C" fn zil_imgproc_color_transform(
    image: *mut ZImage, profile: ZColorProfile, status: *mut ZStatus
) {
    exec_imgproc(image, ColorTransform::new(profile.to_profile()), status);
}

/// Convert an image from its embedded ICC profile (or sRGB if it has none) to another one,
/// which is then embedded
///
/// \param icc: The contents of the profile, e.g. of a `.icc` file
/// \param size: The size of the profile in bytes
#[no_mangle]
pub extern "C" fn zil_imgproc_icc_transform(
    image: *mut ZImage, icc: *const u8, size: usize, status: *mut ZStatus
) {
    guard(status, || {
        let icc = slice(icc, size, "The profile")?.to_vec();
        Ok(IccTransform::new(icc)?.execute(image_mut(image)?)?)
    });
}

/// Apply a math expression to every sample
///
/// \param expression: E.g. `"val * 0.5"` or `"r: r * 1.5"`, samples are 0.0 to 1.0
#[no_mangle]
pub extern "C" fn zil_imgproc_fx(
    image: *mut ZImage, expression: *const c_char, status: *mut ZStatus
) {
    guard(status, || {
        let expression = string(expression, "The expression")?;
        Ok(Fx::new(expression).execute(image_mut(image)?)?)
    });
}

/// Draw one image onto another
///
/// \param image: The image to draw on
/// \param source: The image to draw, which is not changed. It needs the same depth and
/// colorspace
/// \param method: How to combine the two
/// \param x: Where the left of the source goes
/// \param y: Where the top of the source goes
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_composite(
    image: *mut ZImage, source: *const ZImage, method: ZCompositeMethod, x: usize, y: usize,
    status: *mut ZStatus
) {
    composite(image, source, &Composite::new(method.to_composite(), (x, y)), status);
}

/// Draw one image onto another, in the center or a corner
///
/// See `zil_imgproc_composite`
#[no_mangle]
pub extern "C" fn zil_imgproc_composite_gravity(
    image: *mut ZImage, source: *const ZImage, method: ZCompositeMethod, gravity: ZGravity,
    status: *mut ZStatus
) {
    let filter = Composite::new_gravity(method.to_composite(), gravity.to_gravity());
    composite(image, source, &filter, status);
}

fn composite(
    image: *mut ZImage, source: *const ZImage, filter: &Composite, status: *mut ZStatus
) {
    guard(status, || {
        not_same(image, source)?;
        Ok(filter.composite(image_ref(source)?, image_mut(image)?)?)
    });
}

/// Rust's references may not alias, so an image cannot be drawn on itself
fn not_same(image: *const ZImage, source: *const ZImage) -> Result<(), Failure> {
    if ptr::eq(image, source) {
        return Err(Failure::new(
            ZStatusType::ZilImageOperationError,
            "The source is the image itself, use zil_zimg_clone to copy it"
        ));
    }
    Ok(())
}

/// Mix two images: `image = source * alpha + image * (1 - alpha)`
///
/// \param image: The image to change
/// \param source: The image to mix in. It needs the same dimensions, depth and colorspace
/// \param alpha: How much of `source`, 0.0 to 1.0
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_blend(
    image: *mut ZImage, source: *const ZImage, alpha: f32, status: *mut ZStatus
) {
    guard(status, || {
        not_same(image, source)?;
        Ok(Blend::new(alpha).blend(image_ref(source)?, image_mut(image)?)?)
    });
}

/// Recolor an image with a Hald color lookup table
///
/// \param clut: The table, a square image such as 512x512 for level 8
#[no_mangle]
pub extern "C" fn zil_imgproc_hald_clut(
    image: *mut ZImage, clut: *const ZImage, status: *mut ZStatus
) {
    guard(status, || {
        let images = vec![image_ref(image)?.clone(), image_ref(clut)?.clone()];
        let result = exec_multiple(&HaldClut::new(), images)?;
        *image_mut(image)? = result;
        Ok(())
    });
}

/// Join images to the right of, or below, an image
///
/// \param image: The first image, which becomes the result
/// \param others: The images to join to it, which are not changed. They need the same depth
/// and colorspace
/// \param count: The number of images in `others`
/// \param direction: Side by side or top to bottom
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_append(
    image: *mut ZImage, others: *const *const ZImage, count: usize, direction: ZJoinDirection,
    status: *mut ZStatus
) {
    join(image, others, count, &Append::new(direction.to_append()), status);
}

/// Like `zil_imgproc_append`, with a gap between the images
///
/// \param offset: Pixels between the images, negative to overlap them
#[no_mangle]
pub extern "C" fn zil_imgproc_smush(
    image: *mut ZImage, others: *const *const ZImage, count: usize, direction: ZJoinDirection,
    offset: i32, status: *mut ZStatus
) {
    join(image, others, count, &Smush::new(direction.to_smush(), offset), status);
}

fn join<T: OperationsTrait>(
    image: *mut ZImage, others: *const *const ZImage, count: usize, filter: &T,
    status: *mut ZStatus
) {
    guard(status, || {
        let mut images = vec![image_ref(image)?.clone()];
        images.extend(image_list(others, count)?.into_iter().cloned());
        let result = exec_multiple(filter, images)?;
        *image_mut(image)? = result;
        Ok(())
    });
}

/// Average images pixel by pixel, e.g. to reduce the noise of several exposures
///
/// \param images: The images, which are not changed. They need the same dimensions, depth and
/// colorspace
/// \param count: The number of images
/// \param status: Image operation reporter
///
/// \returns A new image, free it with `zil_zimg_free`. Null on errors
#[no_mangle]
pub extern "C" fn zil_imgproc_average(
    images: *const *const ZImage, count: usize, status: *mut ZStatus
) -> *mut ZImage {
    guard(status, || {
        let images = image_list(images, count)?.into_iter().cloned().collect();
        let result = exec_multiple(&AverageSequence::new(), images)?;
        Ok(Box::into_raw(Box::new(result)))
    })
    .unwrap_or(ptr::null_mut())
}

/// Measure how similar two images are, with the structural similarity index (SSIM)
///
/// \returns The mean of every channel, 1.0 if the images are identical. NaN on errors
#[no_mangle]
pub extern "C" fn zil_imgproc_ssim(
    a: *const ZImage, b: *const ZImage, status: *mut ZStatus
) -> f32 {
    guard(status, || Ok(zune_imageprocs::ssim::ssim(image_ref(a)?, image_ref(b)?)?.1))
        .unwrap_or(f32::NAN)
}

/// Make `black` black and `white` white and stretch the values between them over the whole
/// range, with a gamma correction (ImageMagick's `-level`)
///
/// \param image: Non-null image
/// \param black: The black point, a fraction of the largest value (0.1 is 10%)
/// \param white: The white point, a fraction of the largest value
/// \param gamma: 1.0 for none, above 1.0 lightens the middle values
/// \param inverse: Do the opposite (ImageMagick's `+level`): black becomes `black` and white
/// becomes `white`, which lowers the contrast
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_level(
    image: *mut ZImage, black: f64, white: f64, gamma: f64, inverse: bool, status: *mut ZStatus
) {
    let level = if inverse {
        Level::inverse(black, white, gamma)
    } else {
        Level::new(black, white, gamma)
    };
    exec_imgproc(image, level, status);
}

/// Stretch the darkest value to black and the lightest to white (ImageMagick's `-auto-level`)
///
/// \param image: Non-null image
/// \param per_channel: Stretch each channel on its own, which also removes a color cast.
/// Otherwise all channels are stretched together and colors don't change.
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_auto_level(
    image: *mut ZImage, per_channel: bool, status: *mut ZStatus
) {
    exec_imgproc(image, AutoLevel::new().per_channel(per_channel), status);
}

/// Histogram equalization (ImageMagick's `-equalize`)
///
/// \param image: Non-null image
/// \param per_channel: Give each channel its own histogram. Otherwise the histogram is of the
/// brightness, which keeps colors close to what they were.
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_equalize(image: *mut ZImage, per_channel: bool, status: *mut ZStatus) {
    exec_imgproc(image, Equalize::new().per_channel(per_channel), status);
}

/// Find edges: every pixel becomes how much it differs from the surrounding pixels
/// (ImageMagick's `-edge`)
///
/// \param image: Non-null image
/// \param radius: The window is `2 * ceil(radius) + 1` pixels wide, 0 picks 5
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_edge(image: *mut ZImage, radius: f64, status: *mut ZStatus) {
    exec_imgproc(image, Edge::new(radius), status);
}

/// Make the image look raised (ImageMagick's `-emboss`)
///
/// \param image: Non-null image
/// \param radius: The kernel is `2 * ceil(radius) + 1` pixels wide, 0 picks one for `sigma`
/// \param sigma: The standard deviation of the Gaussian, in pixels
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_emboss(
    image: *mut ZImage, radius: f64, sigma: f64, status: *mut ZStatus
) {
    exec_imgproc(image, Emboss::new(radius, sigma), status);
}

/// Reduce speckle noise while keeping edges (ImageMagick's `-despeckle`)
///
/// \param image: Non-null image
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_despeckle(image: *mut ZImage, status: *mut ZStatus) {
    exec_imgproc(image, Despeckle::new(), status);
}

/// Smooth flat areas and keep edges, comparing the brightness of whole pixels
/// (ImageMagick's `-bilateral-blur`)
///
/// \param image: Non-null image
/// \param width: The window's width in pixels
/// \param height: The window's height in pixels
/// \param intensity_sigma: How different brightness may be, in 8 bit levels. 0 or less picks
/// the window's diagonal
/// \param spatial_sigma: How far pixels count, in pixels. 0 or less picks a quarter of the
/// window's diagonal
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_bilateral_blur(
    image: *mut ZImage, width: usize, height: usize, intensity_sigma: f64, spatial_sigma: f64,
    status: *mut ZStatus
) {
    let diagonal = ((width as f64).powi(2) + (height as f64).powi(2)).sqrt();
    let pick = |v: f64, default: f64| if v > 0.0 { v } else { default };
    let blur = BilateralBlur::new(width, height).with_sigmas(
        pick(intensity_sigma, diagonal),
        pick(spatial_sigma, 0.25 * diagonal)
    );
    exec_imgproc(image, blur, status);
}

/// Move the image and wrap it around: what moves out on one side comes back on the other
/// (ImageMagick's `-roll`)
///
/// \param image: Non-null image
/// \param x: Pixels to the right, negative to the left
/// \param y: Pixels down, negative up
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_roll(image: *mut ZImage, x: i64, y: i64, status: *mut ZStatus) {
    exec_imgproc(image, Roll::new(x, y), status);
}

/// Insert `width` columns at `x` and `height` rows at `y`, of one color
/// (ImageMagick's `-splice`)
///
/// \param image: Non-null image
/// \param width: Columns to insert
/// \param height: Rows to insert
/// \param x: Where the columns start, at most the image width
/// \param y: Where the rows start, at most the image height
/// \param fill: The color, 4 floats (red, green, blue, alpha) from 0.0 to 1.0. Null for white
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_splice(
    image: *mut ZImage, width: usize, height: usize, x: usize, y: usize, fill: *const c_float,
    status: *mut ZStatus
) {
    let fill = if fill.is_null() {
        [1.0; 4]
    } else {
        color(fill)
    };
    exec_imgproc(image, Splice::new(width, height, x, y).with_color(fill), status);
}

/// Remove `width` columns starting at `x` and `height` rows starting at `y`
/// (ImageMagick's `-chop`)
///
/// Fails if nothing would be left, or `x` or `y` is outside the image.
///
/// \param image: Non-null image
/// \param width: Columns to remove
/// \param height: Rows to remove
/// \param x: The first column removed
/// \param y: The first row removed
/// \param status: Image operation reporter
#[no_mangle]
pub extern "C" fn zil_imgproc_chop(
    image: *mut ZImage, width: usize, height: usize, x: usize, y: usize, status: *mut ZStatus
) {
    exec_imgproc(image, Chop::new(width, height, x, y), status);
}
