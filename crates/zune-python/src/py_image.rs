/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */
mod numpy_bindings;

use std::any::TypeId;
use std::num::NonZeroU32;
use std::path::PathBuf;

use numpy::{
    dtype, Element, PyArray2, PyArray3, PyArrayDescrMethods, PyArrayMethods, PyUntypedArray,
    PyUntypedArrayMethods
};
use pyo3::exceptions::{PyException, PyIndexError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};
use zune_core::bit_depth::BitType;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace as ZColorSpace;
use zune_core::log::warn;
use zune_core::options::DecoderOptions as ZDecoderOptions;
use zune_image::channel_mask::ChannelMask;
use zune_image::core_filters::colorspace::ColorspaceConv;
use zune_image::core_filters::depth::Depth;
use zune_image::image::Image as ZImage;
use zune_image::traits::OperationsTrait;
use zune_imageprocs::affine::AffineTransform as ZAffineTransform;
use zune_imageprocs::append::Append;
use zune_imageprocs::auto_orient::AutoOrient;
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
use zune_imageprocs::flip::{Flip, FlipDirection as ZFlipDirection};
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
use zune_imageprocs::resize::{Resize, ResizeDimensions};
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

use crate::py_affine::AffineTransform;
use crate::py_enums::{
    alpha_state, ColorProfile, ColorSpace, CompositeMethod, FlipDirection, Gravity, ImageDepth,
    ImageFormat, ImageThresholdType, JoinDirection, MirrorMode, PadMethod, ResizeFit,
    ResizeMethod, SpatialOperation, TransferDirection, TransferFunction, ZImageErrors
};
use crate::py_options::{decoder_options, encoder_options, DecoderOptions, EncoderOptions};

/// A color for the areas `pad` and `rotate` add: one normalized value for every
/// channel, or a normalized `(r, g, b)` / `(r, g, b, a)` tuple
#[derive(FromPyObject, Copy, Clone)]
pub enum FillColor {
    Uniform(f32),
    Rgb((f32, f32, f32)),
    Rgba((f32, f32, f32, f32))
}

impl FillColor {
    /// The color as RGBA, or `None` for a uniform value
    fn rgba(self) -> Option<[f32; 4]> {
        match self {
            FillColor::Uniform(_) => None,
            FillColor::Rgb((r, g, b)) => Some([r, g, b, 1.0]),
            FillColor::Rgba((r, g, b, a)) => Some([r, g, b, a])
        }
    }
}

/// One image, or a sequence of them
#[derive(FromPyObject)]
pub enum Images<'py> {
    One(PyRef<'py, Image>),
    Many(Vec<PyRef<'py, Image>>)
}

impl Images<'_> {
    fn cloned(&self) -> Vec<ZImage> {
        match self {
            Images::One(image) => vec![image.image.clone()],
            Images::Many(images) => images.iter().map(|x| x.image.clone()).collect()
        }
    }
}

/// How long a frame is displayed, in seconds
#[derive(FromPyObject, Copy, Clone)]
pub enum Delay {
    Fraction((usize, usize)),
    Seconds(f64)
}

/// The delay of every frame, or one for each
#[derive(FromPyObject)]
pub enum Delays {
    All(Delay),
    PerFrame(Vec<Delay>)
}

impl Delay {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn fraction(self) -> PyResult<(usize, usize)> {
        match self {
            Delay::Fraction((_, 0)) => {
                Err(PyValueError::new_err("the denominator of a delay cannot be 0"))
            }
            Delay::Fraction(fraction) => Ok(fraction),
            // APNG stores 16 bit numbers, so whole milliseconds up to a minute
            Delay::Seconds(s) if (0.0..=60.0).contains(&s) => {
                Ok(((s * 1000.0).round() as usize, 1000))
            }
            Delay::Seconds(s) if s > 60.0 && s <= 65535.0 => Ok((s.round() as usize, 1)),
            Delay::Seconds(s) => {
                Err(PyValueError::new_err(format!("{s} seconds is not a valid delay")))
            }
        }
    }
}

impl Delays {
    fn for_frames(self, count: usize) -> PyResult<Vec<(usize, usize)>> {
        match self {
            Delays::All(delay) => Ok(vec![delay.fraction()?; count]),
            Delays::PerFrame(delays) if delays.len() == count => {
                delays.into_iter().map(Delay::fraction).collect()
            }
            Delays::PerFrame(delays) => Err(PyValueError::new_err(format!(
                "expected {count} delays, one per frame, but found {}",
                delays.len()
            )))
        }
    }
}

/// Convolution weights, flat or as rows
#[derive(FromPyObject)]
pub enum Weights {
    Flat(Vec<f32>),
    Rows(Vec<Vec<f32>>)
}

fn op_error(name: &str, error: impl std::fmt::Display) -> PyErr {
    PyErr::new::<PyException, _>(format!("{name}: {error}"))
}

/// Run a multi-image operation on `images` and return the single image it leaves
fn exec_multiple<T: OperationsTrait>(op: &T, mut images: Vec<ZImage>) -> PyResult<ZImage> {
    op.execute_multiple(&mut images)
        .map_err(|e| op_error(op.name(), e))?;
    images
        .pop()
        .ok_or_else(|| op_error(op.name(), "the operation left no image"))
}

/// Run `f` on the image itself (`in_place`) or on a copy that is returned
fn apply<F>(img: &mut Image, in_place: bool, f: F) -> PyResult<Option<Image>>
where
    F: FnOnce(&mut ZImage) -> PyResult<()>
{
    if in_place {
        f(&mut img.image)?;
        Ok(None)
    } else {
        let mut copy = img.image.clone();
        f(&mut copy)?;
        Ok(Some(Image::new(copy)))
    }
}

/// Execute a single filter on an image
///
/// This executes anything that implements OperationsTrait, returning an error if the
/// operation returned an error or okay if operation was successful
#[allow(clippy::needless_pass_by_value)]
fn exec_filter<T: OperationsTrait>(
    img: &mut Image, filter: T, in_place: bool
) -> PyResult<Option<Image>> {
    let exec = |image: &mut Image| -> PyResult<()> {
        filter
            .execute(&mut image.image)
            .map_err(|e| op_error(filter.name(), e))
    };
    if in_place {
        exec(img)?;
        Ok(None)
    } else {
        let mut im_clone = img.clone();
        exec(&mut im_clone)?;

        Ok(Some(im_clone))
    }
}

/// The main image class.
///
///
/// # Instantiating
/// One can create a new image class by using one of the static methods to construct one
/// either by using `from_` methods (from_numpy,from_bytes) or using `open` routines to
/// decode a file in disk.
///
/// # Methods.
/// To carry out operations/filters on the image, one can use the methods attached to the class.
/// e.g to get the width after decoding an image, one can use `image.width()` function to achieve that.
///
/// All operations have an `in_place` argument which is usually set to `False`.
/// `in_place` modifies as to whether operations are running in the current copy or if the library
/// should create a copy modify the copy and return it preserving the current copy.
///
/// # Animated images.
/// The library supports animated images from the following formats
/// - png: Animated PNG: The images will be decoded and any blending done,
/// - jpeg-xl: Animated JXL: Decoding is offloaded to the jxl crate, images are rendered to be individual frames
/// - gif: Animated Gif is fully supported
#[pyclass(from_py_object)]
#[derive(Clone)]
pub struct Image {
    pub(crate) image: ZImage
}

impl Image {
    pub(crate) fn new(image: ZImage) -> Image {
        Image { image }
    }
}

#[pymethods]
impl Image {
    /// Applies a bilateral filter to an image.
    ///
    /// it applies the bilateral filtering as described in [here](https://homepages.inf.ed.ac.uk/rbf/CVonline/LOCAL_COPIES/MANDUCHI1/Bilateral_Filtering.html)
    ///
    /// The filter can reduce unwanted noise while keeping edges fairly sharp.
    ///
    /// Sigma values: For simplicity, you can set the 2 sigma values to be the same. If they are small (< 10), the filter will not have much effect, whereas if they are large (> 150), they will have a very strong effect, making the image look "cartoonish".
    ///
    /// # Arguments
    /// - d	Diameter of each pixel neighborhood that is used during filtering. If it is non-positive, it is computed from sigma_space.
    ///
    /// - sigma_color	Filter sigma in the color space.
    ///  A larger value of the parameter means that farther colors within the pixel neighborhood (see sigmaSpace)
    ///  will be mixed together, resulting in larger areas of semi-equal color.
    ///-  sigma_space	Filter sigma in the coordinate space.
    ///  A larger value of the parameter means that farther pixels will influence each other as
    ///   long as their colors are close enough (see sigma_color ).
    ///   When d>0, it specifies the neighborhood size regardless of sigma_space. Otherwise, d is proportional to sigma_space.
    /// - in_place: Whether to perform the conversion in place or to create a copy and convert that
    ///
    /// # Returns
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (d, sigma_color, sigma_space, in_place = false))]
    pub fn bilateral(
        &mut self, d: i32, sigma_color: f32, sigma_space: f32, in_place: bool
    ) -> PyResult<Option<Image>> {
        let filter = BilateralFilter::new(d, sigma_color, sigma_space);
        exec_filter(self, filter, in_place)
    }
    /// Get the image dimensions as a tuple of width and height
    ///
    /// # Returns
    /// -  A tuple in the format `(width,height)`
    pub fn dimensions(&self) -> (usize, usize) {
        self.image.dimensions()
    }
    /// Get the image width
    ///
    /// # Returns
    /// Image width
    pub fn width(&self) -> usize {
        self.image.dimensions().0
    }
    /// Get the image height
    ///
    /// # Returns
    /// Image height
    pub fn height(&self) -> usize {
        self.image.dimensions().1
    }
    /// Get the image colorspace
    ///
    /// # Returns
    /// - The current image colorspace
    ///
    /// # See
    /// - [convert_colorspace](Image::convert_colorspace) : Convert from one colorspace to another
    pub fn colorspace(&self) -> ColorSpace {
        ColorSpace::from(self.image.colorspace())
    }
    /// Convert from one colorspace to another
    ///
    /// # Arguments
    /// - to: The new colorspace to convert to
    /// - in_place: Whether to perform the conversion in place or to create a copy and convert that
    ///
    /// # Returns
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (to, in_place = false))]
    pub fn convert_colorspace(
        &mut self, to: ColorSpace, in_place: bool
    ) -> PyResult<Option<Image>> {
        let color = to.to_colorspace();
        exec_filter(self, ColorspaceConv::new(color), in_place)
    }
    /// Return the image depth
    ///
    /// # Returns
    /// - The image depth
    ///
    /// This also gives you the internal representation of an image
    ///  - Eight: u8 (1 byte per pixel)
    ///  - Sixteen: u16 (2 bytes per pixel)
    ///  - F32: Float f32 (4 bytes per pixel, float type)
    ///  
    pub fn depth(&self) -> ImageDepth {
        ImageDepth::from(self.image.depth())
    }
    /// Save an image to a format
    ///
    /// Not all image formats have encoders enabled
    /// so check by calling `ImageFormat.has_encoder()` which returns a boolean
    /// indicating if the image format has an encoder
    ///
    /// # Arguments
    ///  - file: Filename to save the file to
    ///  - format:  The format to save the file in. If left out, it is chosen from
    ///    the file's extension
    ///  - options: The quality and other settings of the encoder
    ///
    /// # Returns
    ///  - Nothing on success, or Exception  on error
    #[pyo3(signature = (file, format = None, options = None))]
    pub fn save(
        &self, file: PathBuf, format: Option<ImageFormat>, options: Option<EncoderOptions>
    ) -> PyResult<()> {
        let options = encoder_options(options);
        let result = match format {
            Some(format) => {
                self.image.save_to_with_options(file, format.to_imageformat(), options)
            }
            None => self.image.save_with_options(file, options)
        };
        result.map_err(|e| op_error("Error encoding", e))
    }

    /// Resize an image
    ///
    /// # Arguments
    /// - new_width: Out width, how wide the new image should be
    /// - new_height: Out height, how tall the new image should be
    /// - method : Resizing algorithm to use, `ResizeMethod.Lanczos3` by default
    ///  - in_place: Whether to carry out the resize in place or create a clone for which to resize
    /// - fit (keyword only): How the image fits the width and height, `ResizeFit.Exact`
    ///   by default. With `ResizeFit.Percentage` they are percentages of the current size.
    ///
    /// Give only one of `new_width` and `new_height` to scale to that side and keep
    /// the aspect ratio (`fit` is then ignored). With `ResizeFit.Area`, `new_width` is
    /// the number of pixels in total.
    ///
    /// # Returns
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (
        new_width = None,
        new_height = None,
        method = ResizeMethod::Lanczos3,
        in_place = false,
        *,
        fit = ResizeFit::Exact
    ))]
    pub fn resize(
        &mut self, new_width: Option<usize>, new_height: Option<usize>, method: ResizeMethod,
        in_place: bool, fit: ResizeFit
    ) -> PyResult<Option<Image>> {
        let dims = match (new_width, new_height) {
            (Some(w), None) if matches!(fit, ResizeFit::Area) => ResizeDimensions::Area(w),
            (Some(w), Some(h)) => fit.to_dimensions(w, h),
            (Some(w), None) => ResizeDimensions::WidthOnly(w),
            (None, Some(h)) => ResizeDimensions::HeightOnly(h),
            (None, None) => {
                return Err(PyValueError::new_err(
                    "resize needs new_width, new_height or both"
                ))
            }
        };
        exec_filter(self, Resize::new(dims, method.to_resizemethod()), in_place)
    }
    /// Crop an image
    ///
    /// # Arguments
    /// - width: Out width, how wide the new image should be
    /// - height: Out height, how tall the new image should be
    /// - x : How many pixels horizontally from the origin should the cropping start from
    /// - y : How many pixels vertically from the origin should the cropping start from.
    ///
    ///  - in_place: Whether to carry out the crop in place or create a clone for which to crop
    ///
    /// Origin is defined from the top left of the image.
    ///
    /// # Returns
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (width, height, x, y, in_place = false))]
    pub fn crop(
        &mut self, width: usize, height: usize, x: usize, y: usize, in_place: bool
    ) -> PyResult<Option<Image>> {
        exec_filter(self, Crop::new(width, height, x, y), in_place)
    }
    /// Transpose the image.
    ///
    /// This rewrites pixels into `dst(i,j)=src(j,i)`
    ///
    /// # Arguments
    /// - inplace: Whether to transpose the image in place or generate a clone
    /// and transpose the new clone
    ///
    /// # Returns
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (in_place = false))]
    pub fn transpose(&mut self, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Transpose, in_place)
    }

    /// Convert from one depth to another
    ///
    /// The following are the depth conversion details
    ///  
    /// - INT->Float : Convert to float and divide by max value for the previous integer type(255 for u8,65535 for u16).
    /// - Float->Int : Multiply by max value of the new depth (255->Eight,65535->16)
    /// - smallInt->Int :  Multiply by (MAX_LARGE_INT/MAX_SMALL_INT)
    /// - LargeInt->SmallInt: Divide by (MAX_LARGE_INT/MAX_SMALL_INT)  
    ///
    /// # Arguments
    /// - to: The new depth to convert to
    /// - in_place: Whether to perform the conversion in place or to create a copy and convert that
    ///
    /// # Returns
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (to, in_place = false))]
    pub fn convert_depth(&mut self, to: ImageDepth, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Depth::new(to.to_depth()), in_place)
    }
    /// Applies a fixed-level threshold to each array element.
    ///
    /// Thresholding works best for grayscale images, passing a colored image
    /// does not implicitly convert it to grayscale, you need to do that explicitly
    ///
    /// # Arguments
    ///  - value: Non-zero value assigned to the pixels for which the condition is satisfied
    ///  - method: The thresholding method used, defaults to binary which generates a black
    /// and white image from a grayscale image
    ///  - in_place: Whether to perform the operation in-place or to clone and return a copy
    ///
    /// # Returns
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (value, method = ImageThresholdType::Binary, in_place = false))]
    pub fn threshold(
        &mut self, value: f32, method: ImageThresholdType, in_place: bool
    ) -> PyResult<Option<Image>> {
        exec_filter(self, Threshold::new(value, method.to_threshold()), in_place)
    }
    /// Invert (negate) an image
    ///
    /// # Arguments
    ///  - in_place: Whether to perform the operation in-place or to clone and return a copy
    ///
    /// # Returns
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (in_place = false))]
    pub fn invert(&mut self, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Invert, in_place)
    }

    /// Blur the image using a box blur operation
    ///
    /// # Arguments
    ///  - in_place: Whether to perform the operation in-place or to clone and return a copy
    ///
    /// # Returns
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (radius, in_place = false))]
    pub fn box_blur(&mut self, radius: usize, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, BoxBlur::new(radius), in_place)
    }

    /// Adjust the exposure and black level of the image
    ///
    /// Each sample becomes `(sample - black_point) * exposure`.
    ///
    ///#  Arguments
    /// - exposure: A linear multiplier. `1.0` leaves the image unchanged, `2.0` doubles
    ///   the brightness and `0.5` halves it; zero or negative values give black.
    /// - black_point: Black level to subtract first, from `0.0` to `1.0` of the full
    ///   range (values outside are clamped). Default is zero.
    ///
    /// For 8 bit and 16 bit images, values are clamped to their limits,
    /// for floating point, no clamping occurs
    ///
    /// # Returns
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (exposure, black_point = 0.0, in_place = false))]
    pub fn exposure(
        &mut self, exposure: f32, black_point: f32, in_place: bool
    ) -> PyResult<Option<Image>> {
        exec_filter(self, Exposure::new(exposure, black_point), in_place)
    }

    /// Creates a vertical mirror image by reflecting
    /// the pixels around the central x-axis.
    ///
    /// ```text
    ///
    ///old image     new image
    /// ┌─────────┐   ┌──────────┐
    /// │a b c d e│   │f g h i j │
    /// │f g h i j│   │a b c d e │
    /// └─────────┘   └──────────┘
    /// ```
    ///
    /// # Returns
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (in_place = false))]
    pub fn vertical_flip(&mut self, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Flip::new(ZFlipDirection::Vertical), in_place)
    }

    /// Creates a horizontal mirror image by
    /// reflecting the pixels around the central y-axis
    ///
    ///```text
    ///old image     new image
    ///┌─────────┐   ┌──────────┐
    ///│a b c d e│   │e d b c a │
    ///│f g h i j│   │j i h g f │
    ///└─────────┘   └──────────┘
    ///```
    ///
    /// # Returns
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (in_place = false))]
    pub fn horizontal_flip(&mut self, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Flip::new(ZFlipDirection::Horizontal), in_place)
    }
    /// Gamma adjust an image
    ///
    /// Supports 8 bit, 16 bit and float images.
    ///
    /// # Arguments
    /// - gamma: The gamma value, typically from 0.8 to 2.3
    ///
    /// # Returns
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (gamma, in_place = false))]
    pub fn gamma(&mut self, gamma: f32, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Gamma::new(gamma), in_place)
    }

    /// Blur the image using a gaussian blur filter
    ///
    /// # Arguments
    ///   - sigma: Strength of blur
    ///  - in_place: Whether to perform the operation in-place or to clone and return a copy
    ///
    /// # Returns
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (sigma, in_place = false))]
    pub fn gaussian_blur(&mut self, sigma: f32, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Blur::new(sigma), in_place)
    }

    /// Auto orient the image based on the exif metadata
    ///
    ///
    /// This operation is also a no-op if the image does not have
    /// exif metadata
    #[pyo3(signature = (in_place = false))]
    pub fn auto_orient(&mut self, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, AutoOrient, in_place)
    }

    /// Calculate the sobel derivative of an image
    ///
    /// This uses the standard 3x3 [Gx and Gy matrix](https://en.wikipedia.org/wiki/Sobel_operator)
    ///
    /// Gx matrix
    /// ```text
    ///   -1, 0, 1,
    ///   -2, 0, 2,
    ///   -1, 0, 1
    /// ```
    /// Gy matrix
    /// ```text
    /// -1,-2,-1,
    ///  0, 0, 0,
    ///  1, 2, 1
    /// ```
    ///
    ///  # Arguments
    /// - in-place: Whether to carry the operation in place or clone and operate on the copy
    #[pyo3(signature = (in_place = false))]
    pub fn sobel(&mut self, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Sobel, in_place)
    }
    /// Calculate the scharr derivative of an image
    ///
    /// The image is convolved with the following 3x3 matrix
    ///
    ///
    /// Gx matrix
    /// ```text
    ///   -3, 0,  3,
    ///  -10, 0, 10,
    ///   -3, 0,  3
    /// ```
    /// Gy matrix
    /// ```text
    /// -3,-10,-3,
    ///  0,  0, 0,
    ///  3, 10, 3
    /// ```
    ///
    ///  # Arguments
    /// - in-place: Whether to carry the operation in place or clone and operate on the copy
    #[pyo3(signature = (in_place = false))]
    pub fn scharr(&mut self, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Scharr, in_place)
    }

    /// Linearly stretches the contrast in an image in place,
    /// sending lower to image minimum and upper to image maximum.
    ///
    /// Arguments:
    ///
    /// - lower: Samples at or below this become black
    /// - upper: Samples at or above this become white; must be greater than `lower`
    ///
    /// Both are in the image's own sample range: `0`-`255` for 8 bit images,
    /// `0`-`65535` for 16 bit images and `0.0`-`1.0` for float images.
    ///
    ///
    /// Returns:
    ///
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (lower, upper, in_place = false))]
    pub fn stretch_contrast(
        &mut self, lower: f32, upper: f32, in_place: bool
    ) -> PyResult<Option<Image>> {
        let stretch_contrast = StretchContrast::new(lower, upper);

        exec_filter(self, stretch_contrast, in_place)
    }
    /// Convert the image bytes to a numpy array
    ///
    /// For grayscale data the array is a 2-D numpy array of shape
    ///  `(height, width)`
    ///
    /// For other image types, the array is a 3-D numpy array of shape
    /// `(height, width, colorspace_components)`.
    /// This means that e.g for a 640x480 rgb image numpy shape will return `(480, 640, 3)`
    ///
    /// Colorspace is important in determining output.
    ///
    /// RGB colorspace is arranged as `R`,`G`,`B` , BGR is arranged as `B`,`G`,`R`
    ///
    ///
    /// # Array type:
    ///
    /// The array type is determined by the  image depths/ image bit-type
    ///
    /// The following mappings are considered.
    ///
    /// - ZImageDepth::Eight -> dtype=uint8
    /// - ZImageDepth::Sixteen -> dtype=uint16
    /// - ZimageDepth::F32  -> dtype=float32
    ///
    /// ## Dtype
    ///  
    ///
    /// # Returns:
    ///
    ///  A numpy representation of the image if okay.
    ///
    /// An error in case something went wrong
    pub fn to_numpy<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        match self.image.depth().bit_type() {
            BitType::U8 => Ok(self.to_numpy_generic::<u8>(py, ImageDepth::U8)?),
            BitType::U16 => Ok(self.to_numpy_generic::<u16>(py, ImageDepth::U16)?),
            BitType::F32 => Ok(self.to_numpy_generic::<f32>(py, ImageDepth::F32)?),
            d => Err(PyErr::new::<PyException, _>(format!(
                "Error converting to depth {d:?}"
            )))
        }
    }
    /// Open an image from a file path
    ///
    ///
    /// - Arguments
    ///
    /// file: A string pointing to the file path
    #[staticmethod]
    #[pyo3(signature = (file, options = None))]
    fn open(file: PathBuf, options: Option<DecoderOptions>) -> PyResult<Image> {
        match ZImage::open_with_options(file, decoder_options(options)) {
            Ok(img) => Ok(Image::new(img)),
            Err(e) => Err(PyErr::new::<PyException, _>(format!("Error opening image file: {e}")))
        }
    }
    /// Decode an encoded image held in memory
    ///
    /// # Arguments
    /// - bytes: The contents of an image file
    /// - options: Limits and other settings of the decoder
    #[staticmethod]
    #[pyo3(signature = (bytes, options = None))]
    fn from_bytes(bytes: &[u8], options: Option<DecoderOptions>) -> PyResult<Image> {
        match options {
            Some(options) => decode_with_options(bytes, options.options),
            None => decode_image(bytes)
        }
    }

    /// Convert a numpy array into an image.
    ///
    /// The elements in the numpy array are treated as pixels
    ///
    ///
    /// The numpy array can be a 2 dimensional array for which the image will be treated as grayscale/luma
    /// or a three dimensional array for which the image colorspace is determined by the dimensions of the third axis
    ///
    ///
    /// The array is expected to be contiguous and the array should not be mutably borrowed from the size
    #[staticmethod]
    #[pyo3(signature = (array, colorspace = None))]
    fn from_numpy(
        array: &Bound<'_, PyUntypedArray>, colorspace: Option<ColorSpace>
    ) -> PyResult<Image> {
        from_numpy(array, colorspace)
    }

    /// Blend two images together.
    ///
    /// The formula for blend is
    ///
    /// ```text
    /// dest =  (src_alpha * src_image) + (1 - src_alpha) * self.image
    /// ```
    ///
    /// Alpha channel is ignored
    ///
    ///
    /// # Arguments
    /// - image: The image we are blending with, this is considered as the source image(src_image) in the above formula.
    /// - src_alpha: The source alpha. A value of 1 will cause the source to completely fill the image, a value of
    ///  0 will cause the destination image to completely fill the image.
    ///
    ///
    /// Returns:
    ///
    ///  - If `in_place=True`: Nothing on success, on error returns error that occurred
    ///  - If `in_place=False`: An image copy on success on error, returns error that occurred
    #[pyo3(signature = (image,src_alpha, in_place = false))]
    pub fn blend(
        &mut self, image: &Image, src_alpha: f32, in_place: bool
    ) -> PyResult<Option<Image>> {
        let filter = Blend::new(src_alpha);
        let to_err =
            |error| PyErr::new::<PyException, _>(format!("Error blending: {error:?}"));

        // the source is only borrowed, so it is never copied
        if in_place {
            filter.blend(&image.image, &mut self.image).map_err(to_err)?;
            Ok(None)
        } else {
            let mut blended = self.image.clone();
            filter.blend(&image.image, &mut blended).map_err(to_err)?;
            Ok(Some(Image::new(blended)))
        }
    }

    /// Adjust the hue saturation and lightness of an image
    ///
    /// - hue: The hue rotation argument. This is usually a value between 0 and 360 degrees
    ///
    /// -saturation: The saturation scaling factor, a value of 0 produces a grayscale image, 1 has no effect, other values lie withing that spectrum
    ///  > 1 produces vibrant cartoonish color
    ///
    /// - lightness: The lightness scaling factor, a value greater than 0, values less than or equal to zero
    /// produce a black image, higher values increase the brightness of the image, 1.0 doesn't do anything
    /// to image lightness

    #[pyo3(signature = (hue,saturation,lightness, in_place = false))]
    pub fn hsl_adjust(
        &mut self, hue: f32, saturation: f32, lightness: f32, in_place: bool
    ) -> PyResult<Option<Image>> {
        let filter = HsvAdjust::new(hue, saturation, lightness);
        exec_filter(self, filter, in_place)
    }

    /// Applies a median filter of given radius to an image. Each output pixel is the median
    /// of the pixels in a `(2 * radius + 1) * (2 * radius + 1)` kernel of pixels in the input image.
    ///
    /// - radius: Median filter radius
    #[pyo3(signature=(radius,in_place=false))]
    pub fn median_filter(&mut self, radius: usize, in_place: bool) -> PyResult<Option<Image>> {
        let filter = MedianBlur::new(radius);
        exec_filter(self, filter, in_place)
    }

    /// Make `black` black and `white` white, and stretch the values between them over the
    /// whole range, with a gamma correction
    ///
    /// # Arguments
    /// - black, white: The points, as fractions of the largest value: `0.1` is 10%
    /// - gamma: `1.0` for none, above 1 lightens the middle values
    /// - inverse: Do the opposite: black becomes `black` and white `white`, which lowers
    ///   the contrast
    #[pyo3(signature = (black, white, gamma = 1.0, inverse = false, in_place = false))]
    pub fn level(
        &mut self, black: f64, white: f64, gamma: f64, inverse: bool, in_place: bool
    ) -> PyResult<Option<Image>> {
        let level = if inverse {
            Level::inverse(black, white, gamma)
        } else {
            Level::new(black, white, gamma)
        };
        exec_filter(self, level, in_place)
    }

    /// Stretch the darkest value to black and the lightest to white
    ///
    /// # Arguments
    /// - per_channel: Stretch each channel on its own, which also removes a color cast.
    ///   By default all channels are stretched together, so colors don't change.
    #[pyo3(signature = (per_channel = false, in_place = false))]
    pub fn auto_level(&mut self, per_channel: bool, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, AutoLevel::new().per_channel(per_channel), in_place)
    }

    /// Spread the values over the whole range, so each part of it is used by about as
    /// many pixels (histogram equalization)
    ///
    /// # Arguments
    /// - per_channel: Give each channel its own histogram. By default the histogram is of
    ///   the brightness, which keeps colors close to what they were.
    #[pyo3(signature = (per_channel = false, in_place = false))]
    pub fn equalize(&mut self, per_channel: bool, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Equalize::new().per_channel(per_channel), in_place)
    }

    /// Find edges: every pixel becomes how much it differs from the surrounding pixels
    ///
    /// # Arguments
    /// - radius: The window is `2 * ceil(radius) + 1` pixels wide, `0` picks 5
    #[pyo3(signature = (radius = 1.0, in_place = false))]
    pub fn edge(&mut self, radius: f64, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Edge::new(radius), in_place)
    }

    /// Make the image look raised, as if pressed into metal
    ///
    /// # Arguments
    /// - radius: The kernel is `2 * ceil(radius) + 1` pixels wide, `0` picks one for `sigma`
    /// - sigma: The standard deviation of the Gaussian, in pixels
    #[pyo3(signature = (radius = 1.0, sigma = 1.0, in_place = false))]
    pub fn emboss(&mut self, radius: f64, sigma: f64, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Emboss::new(radius, sigma), in_place)
    }

    /// Reduce speckle noise while keeping edges (Crimmins' hull algorithm)
    #[pyo3(signature = (in_place = false))]
    pub fn despeckle(&mut self, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Despeckle::new(), in_place)
    }

    /// Smooth flat areas and keep edges, comparing the brightness of whole pixels
    ///
    /// # Arguments
    /// - width, height: The window in pixels; `height` defaults to `width`
    /// - intensity_sigma: How different brightness may be, in 8 bit levels; the window's
    ///   diagonal by default
    /// - spatial_sigma: How far pixels count, in pixels; a quarter of the diagonal by
    ///   default
    #[pyo3(signature = (width, height = None, intensity_sigma = None, spatial_sigma = None, in_place = false))]
    #[allow(clippy::cast_precision_loss)]
    pub fn bilateral_blur(
        &mut self, width: usize, height: Option<usize>, intensity_sigma: Option<f64>,
        spatial_sigma: Option<f64>, in_place: bool
    ) -> PyResult<Option<Image>> {
        let height = height.unwrap_or(width);
        let diagonal = ((width * width + height * height) as f64).sqrt();
        let blur = BilateralBlur::new(width, height).with_sigmas(
            intensity_sigma.unwrap_or(diagonal),
            spatial_sigma.unwrap_or(0.25 * diagonal)
        );
        exec_filter(self, blur, in_place)
    }

    /// Move the image and wrap it around: what moves out on one side comes back on the
    /// other
    ///
    /// # Arguments
    /// - x: Pixels to the right, negative to the left
    /// - y: Pixels down, negative up
    #[pyo3(signature = (x, y, in_place = false))]
    pub fn roll(&mut self, x: i64, y: i64, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Roll::new(x, y), in_place)
    }

    /// Insert `width` columns at `x` and `height` rows at `y`, of one color
    ///
    /// # Arguments
    /// - x, y: Where they start, limited to the image's size
    /// - fill: One normalized value, or a normalized `(r, g, b)` or `(r, g, b, a)`
    ///   tuple. White by default.
    #[pyo3(signature = (width, height, x, y, fill = FillColor::Uniform(1.0), in_place = false))]
    pub fn splice(
        &mut self, width: usize, height: usize, x: usize, y: usize, fill: FillColor,
        in_place: bool
    ) -> PyResult<Option<Image>> {
        let color = match fill {
            FillColor::Uniform(v) => [v, v, v, 1.0],
            other => other.rgba().unwrap_or([1.0; 4])
        };
        exec_filter(self, Splice::new(width, height, x, y).with_color(color), in_place)
    }

    /// Remove `width` columns starting at `x` and `height` rows starting at `y`
    ///
    /// Raises an error if nothing would be left, or `x` or `y` is past the image.
    #[pyo3(signature = (width, height, x, y, in_place = false))]
    pub fn chop(
        &mut self, width: usize, height: usize, x: usize, y: usize, in_place: bool
    ) -> PyResult<Option<Image>> {
        exec_filter(self, Chop::new(width, height, x, y), in_place)
    }

    /// Whether the image has more than one frame
    pub fn is_animated(&self) -> bool {
        self.image.is_animated()
    }

    /// The number of frames in the image
    pub fn frames_len(&self) -> usize {
        self.image.frames_len()
    }

    /// Encode the image into a format and return the encoded bytes
    ///
    /// The format needs an encoder, see `ImageFormat.has_encoder()`.
    #[pyo3(signature = (format, options = None))]
    pub fn to_bytes<'py>(
        &self, py: Python<'py>, format: ImageFormat, options: Option<EncoderOptions>
    ) -> PyResult<Bound<'py, PyBytes>> {
        let bytes = self
            .image
            .write_to_vec_with_options(format.to_imageformat(), encoder_options(options))
            .map_err(|e| op_error("Error encoding", e))?;
        Ok(PyBytes::new(py, &bytes))
    }

    /// Create an image where every sample has the same value
    ///
    /// # Arguments
    /// - value: The sample value, in the depth's range: `0`-`255` for `ImageDepth.U8`,
    ///   `0`-`65535` for `ImageDepth.U16`, and usually `0.0`-`1.0` for `ImageDepth.F32`
    /// - width, height: The image dimensions
    /// - colorspace: The image colorspace, `ColorSpace.RGB` by default
    /// - depth: The image depth, `ImageDepth.U8` by default
    #[staticmethod]
    #[pyo3(signature = (value, width, height, colorspace = ColorSpace::RGB, depth = ImageDepth::U8))]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn fill(
        value: f64, width: usize, height: usize, colorspace: ColorSpace, depth: ImageDepth
    ) -> PyResult<Image> {
        let colorspace = colorspace.to_colorspace();
        if colorspace.num_components() == 0 {
            return Err(PyValueError::new_err("fill needs a known colorspace"));
        }
        let in_range = |max: f64| {
            if (0.0..=max).contains(&value) {
                Ok(value)
            } else {
                Err(PyValueError::new_err(format!(
                    "fill value {value} is outside 0-{max} for {depth:?}"
                )))
            }
        };
        let image = match depth {
            ImageDepth::U8 => ZImage::fill(in_range(255.0)? as u8, colorspace, width, height),
            ImageDepth::U16 => ZImage::fill(in_range(65535.0)? as u16, colorspace, width, height),
            ImageDepth::F32 => ZImage::fill(value as f32, colorspace, width, height),
            ImageDepth::Unknown => return Err(PyValueError::new_err("fill needs a known depth"))
        };
        Ok(Image::new(image))
    }

    /// Limit later operations to some channels, like ImageMagick's `-channel`
    ///
    /// `channels` names the channels: letters in any order (`"R"`, `"GB"`, `"RGBA"`,
    /// `"CMYK"`), names (`"red"`, `"alpha"`, `"rgb"`, `"all"`, ...), or channel
    /// numbers separated by commas (`"0,2"`). `None` selects every channel again.
    ///
    /// Operations that change the image's shape (resize, rotate, crop, colorspace
    /// or depth conversion, ...) still apply to every channel; other operations
    /// leave the channels that are not selected unchanged. Filters that normally
    /// skip alpha change it too when the mask names alpha.
    #[pyo3(signature = (channels = None))]
    pub fn set_channel_mask(&mut self, channels: Option<&str>) -> PyResult<()> {
        let mask = match channels {
            Some(channels) => ChannelMask::parse(channels).map_err(PyValueError::new_err)?,
            None => ChannelMask::ALL
        };
        self.image.set_channel_mask(mask);
        Ok(())
    }

    /// The channels operations may change, in the form `set_channel_mask` accepts
    /// (`"all"` when no mask is set)
    pub fn channel_mask(&self) -> String {
        self.image.channel_mask().to_string()
    }

    /// The embedded ICC profile, or `None` if the image has none
    pub fn icc_profile<'py>(&self, py: Python<'py>) -> Option<Bound<'py, PyBytes>> {
        self.image
            .metadata()
            .icc_chunk()
            .map(|icc| PyBytes::new(py, icc))
    }

    /// Embed an ICC profile in the image, or remove it with `None`
    ///
    /// This only changes the metadata, not the pixels; use `icc_transform` to
    /// convert the pixels into a profile.
    #[pyo3(signature = (icc))]
    pub fn set_icc_profile(&mut self, icc: Option<Vec<u8>>) {
        match icc {
            Some(icc) => self.image.metadata_mut().set_icc_chunk(icc),
            None => {
                self.image.metadata_mut().remove_icc_chunk();
            }
        }
    }

    /// Flip the image
    ///
    /// # Arguments
    /// - direction: `FlipDirection.Horizontal` mirrors left to right,
    ///   `FlipDirection.Vertical` top to bottom, and `FlipDirection.Rotate180` both
    #[pyo3(signature = (direction, in_place = false))]
    pub fn flip(&mut self, direction: FlipDirection, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Flip::new(direction.to_flip()), in_place)
    }

    /// Reflect one half of the image onto the other half
    ///
    /// # Arguments
    /// - mode: The half to keep, e.g. `MirrorMode.West` keeps the left half
    #[pyo3(signature = (mode, in_place = false))]
    pub fn mirror(&mut self, mode: MirrorMode, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Mirror::new(mode.to_mirror()), in_place)
    }

    /// Rotate the image clockwise by an angle in degrees
    ///
    /// The canvas grows to hold the whole rotated image.
    ///
    /// # Arguments
    /// - angle: Degrees clockwise; negative values rotate counter-clockwise
    /// - background: The color of the corners a rotation uncovers (angles that are
    ///   not a multiple of 90). One normalized value for every channel, or a
    ///   normalized `(r, g, b)` or `(r, g, b, a)` tuple. Black by default.
    #[pyo3(signature = (angle, background = None, in_place = false))]
    pub fn rotate(
        &mut self, angle: f32, background: Option<FillColor>, in_place: bool
    ) -> PyResult<Option<Image>> {
        let filter = match background {
            None => Rotate::new(angle),
            Some(color) => match color.rgba() {
                Some(rgba) => Rotate::new(angle).with_background_rgba(rgba),
                None => match color {
                    FillColor::Uniform(v) => Rotate::new_with_bg_color(angle, v),
                    _ => unreachable!()
                }
            }
        };
        exec_filter(self, filter, in_place)
    }

    /// Add a border around the image
    ///
    /// # Arguments
    /// - left, top: Pixels to add on the left and on the top
    /// - right, bottom: Pixels to add on the right and on the bottom; they default
    ///   to `left` and `top`, so `pad(10, 5)` adds 10 on each side and 5 above and below
    /// - method: `PadMethod.Constant` fills with `fill`, `PadMethod.Replicate`
    ///   repeats the edge pixels
    /// - fill: The border color for `PadMethod.Constant`: one normalized value
    ///   for every channel, or a normalized `(r, g, b)` or `(r, g, b, a)` tuple.
    ///   Black by default.
    #[pyo3(signature = (
        left,
        top,
        right = None,
        bottom = None,
        method = PadMethod::Constant,
        fill = FillColor::Uniform(0.0),
        in_place = false
    ))]
    #[allow(clippy::too_many_arguments)]
    pub fn pad(
        &mut self, left: usize, top: usize, right: Option<usize>, bottom: Option<usize>,
        method: PadMethod, fill: FillColor, in_place: bool
    ) -> PyResult<Option<Image>> {
        let pad = Pad::new_sides(
            left,
            top,
            right.unwrap_or(left),
            bottom.unwrap_or(top),
            method.to_pad()
        );
        let pad = match (fill, fill.rgba()) {
            (_, Some(rgba)) => pad.with_fill_rgba(rgba),
            (FillColor::Uniform(v), None) => pad.with_fill(v),
            _ => unreachable!()
        };
        exec_filter(self, pad, in_place)
    }

    /// Cut away a border whose color matches the image corners
    ///
    /// # Arguments
    /// - fuzz: How different a color can be from the corner and still be trimmed,
    ///   from `0.0` (exact match) to `1.0`
    #[pyo3(signature = (fuzz = 0.0, in_place = false))]
    pub fn trim(&mut self, fuzz: f32, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Trim::new(fuzz), in_place)
    }

    /// Brighten or darken the image
    ///
    /// # Arguments
    /// - value: From `-1.0` (black) to `1.0` (white); the amount added to every
    ///   sample, as a fraction of the full range
    #[pyo3(signature = (value, in_place = false))]
    pub fn brighten(&mut self, value: f32, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Brighten::new(value), in_place)
    }

    /// Change the contrast of the image
    ///
    /// # Arguments
    /// - contrast: From `-255.0` (flat grey) to `255.0` (maximum contrast);
    ///   `0.0` leaves the image unchanged
    #[pyo3(signature = (contrast, in_place = false))]
    pub fn contrast(&mut self, contrast: f32, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Contrast::new(contrast), in_place)
    }

    /// Sharpen the image with an unsharp mask
    ///
    /// # Arguments
    /// - sigma: Strength of the gaussian blur the mask is made from
    /// - threshold: Smallest difference between the image and its blur that is
    ///   sharpened, in 8 bit or 16 bit units. `0` sharpens everything.
    /// - percentage: How much of the difference is added back, `100` adds all of it
    #[pyo3(signature = (sigma, threshold = 0, percentage = 100, in_place = false))]
    pub fn sharpen(
        &mut self, sigma: f32, threshold: u16, percentage: u8, in_place: bool
    ) -> PyResult<Option<Image>> {
        exec_filter(self, Sharpen::new(sigma, threshold, percentage), in_place)
    }

    /// Convolve the image with a 3x3, 5x5 or 7x7 kernel
    ///
    /// # Arguments
    /// - weights: The kernel, as 9, 25 or 49 numbers or as 3, 5 or 7 rows
    ///   (a 2-D numpy array works too)
    /// - scale: Every result is multiplied by this, e.g. `1/9` for a 3x3 mean
    #[pyo3(signature = (weights, scale = 1.0, in_place = false))]
    pub fn convolve(
        &mut self, weights: Weights, scale: f32, in_place: bool
    ) -> PyResult<Option<Image>> {
        let weights = match weights {
            Weights::Flat(w) => w,
            Weights::Rows(rows) => {
                if rows.iter().any(|r| r.len() != rows.len()) {
                    return Err(PyValueError::new_err("convolve weights must be square"));
                }
                rows.concat()
            }
        };
        let filter = Convolve::try_new(weights, scale).map_err(|e| op_error("convolve", e))?;
        exec_filter(self, filter, in_place)
    }

    /// Transform the colors with a 4x5 matrix
    ///
    /// Each output channel is `m[i][0]*r + m[i][1]*g + m[i][2]*b + m[i][3]*a + m[i][4]`,
    /// with samples normalized to `0.0`-`1.0`. The image is processed as RGBA and
    /// converted back to its colorspace.
    ///
    /// # Arguments
    /// - matrix: Four rows (r, g, b, a) of five numbers
    #[pyo3(signature = (matrix, in_place = false))]
    pub fn color_matrix(
        &mut self, matrix: Vec<Vec<f32>>, in_place: bool
    ) -> PyResult<Option<Image>> {
        let rows: Vec<[f32; 5]> = matrix
            .iter()
            .map(|row| <[f32; 5]>::try_from(row.as_slice()))
            .collect::<Result<_, _>>()
            .map_err(|_| PyValueError::new_err("color_matrix needs rows of five numbers"))?;
        let matrix: [[f32; 5]; 4] = rows
            .try_into()
            .map_err(|_| PyValueError::new_err("color_matrix needs four rows"))?;
        exec_filter(self, ColorMatrix::new(matrix), in_place)
    }

    /// Apply an affine transform
    ///
    /// Each output point is `(a*x + b*y + tx, c*x + d*y + ty)`. The canvas grows to
    /// hold the whole result.
    ///
    /// # Arguments
    /// - a, b, c, d: The 2x2 matrix `[[a, b], [c, d]]`; it must be invertible
    /// - tx, ty: Translation in pixels
    #[pyo3(signature = (a, b, c, d, tx = 0.0, ty = 0.0, in_place = false))]
    #[allow(clippy::too_many_arguments, clippy::many_single_char_names)]
    pub fn affine_transform(
        &mut self, a: f32, b: f32, c: f32, d: f32, tx: f32, ty: f32, in_place: bool
    ) -> PyResult<Option<Image>> {
        exec_filter(self, ZAffineTransform::new(a, b, c, d, tx, ty), in_place)
    }

    /// Replace each pixel with a statistic of its neighbourhood
    ///
    /// # Arguments
    /// - radius: The neighbourhood is a square `2 * radius + 1` pixels wide
    /// - operation: What to compute, e.g. `SpatialOperation.Maximum` (dilate) or
    ///   `SpatialOperation.Minimum` (erode)
    #[pyo3(signature = (radius, operation, in_place = false))]
    pub fn spatial(
        &mut self, radius: usize, operation: SpatialOperation, in_place: bool
    ) -> PyResult<Option<Image>> {
        exec_filter(self, SpatialOps::new(radius, operation.to_spatial()), in_place)
    }

    /// Convert between gamma-encoded and linear-light samples
    ///
    /// # Arguments
    /// - function: The transfer function, e.g. `TransferFunction.Srgb`
    /// - direction: `TransferDirection.GammaToLinear` or `TransferDirection.LinearToGamma`
    #[pyo3(signature = (function, direction, in_place = false))]
    pub fn transfer_curve(
        &mut self, function: TransferFunction, direction: TransferDirection, in_place: bool
    ) -> PyResult<Option<Image>> {
        let filter = TransferCurve::new(function.to_transfer(), direction.to_conversion());
        exec_filter(self, filter, in_place)
    }

    /// Multiply the color channels by alpha
    ///
    /// A no-op for images without alpha.
    #[pyo3(signature = (in_place = false))]
    pub fn premultiply_alpha(&mut self, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, PremultiplyAlpha::new(alpha_state(true)), in_place)
    }

    /// Divide the color channels by alpha, undoing `premultiply_alpha`
    ///
    /// Lossy for 8 and 16 bit images. A no-op for images without alpha.
    #[pyo3(signature = (in_place = false))]
    pub fn unpremultiply_alpha(&mut self, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, PremultiplyAlpha::new(alpha_state(false)), in_place)
    }

    /// Convert the pixels into a built-in color profile and embed that profile
    ///
    /// The source is the embedded ICC profile, or sRGB if there is none. Supports
    /// RGB, RGBA and Luma.
    #[pyo3(signature = (profile, in_place = false))]
    pub fn color_transform(
        &mut self, profile: ColorProfile, in_place: bool
    ) -> PyResult<Option<Image>> {
        exec_filter(self, ColorTransform::new(profile.to_profile()), in_place)
    }

    /// Convert the pixels into the ICC profile in `icc` and embed it
    ///
    /// The source is the embedded profile, or sRGB if there is none. Supports RGB,
    /// RGBA and Luma.
    ///
    /// # Arguments
    /// - icc: The destination profile, e.g. the contents of a `.icc` file
    #[pyo3(signature = (icc, in_place = false))]
    pub fn icc_transform(&mut self, icc: Vec<u8>, in_place: bool) -> PyResult<Option<Image>> {
        let filter = IccTransform::new(icc).map_err(|e| op_error("icc_transform", e))?;
        exec_filter(self, filter, in_place)
    }

    /// Apply a math expression to every pixel
    ///
    /// Variables: `val` (the current sample), the channels by name (`r, g, b, a`,
    /// `h, s, l`, `c, m, y, k`, `luma`, ...) or number (`c0, c1, ...`), `i, j` (pixel
    /// x and y), `w, h` (image size), `rand`, `img_min`, `img_max` and `img_mean`.
    /// Samples are normalized to `0.0`-`1.0`.
    ///
    /// Prefix a channel and a colon to change only that channel, e.g. `"r: r * 1.5"`;
    /// without a prefix every color channel gets the result, e.g. `"val * 0.5"`.
    #[pyo3(signature = (expression, in_place = false))]
    pub fn fx(&mut self, expression: &str, in_place: bool) -> PyResult<Option<Image>> {
        exec_filter(self, Fx::new(expression), in_place)
    }

    /// Draw another image on top of this one
    ///
    /// The image keeps its size; the parts of `image` that fall outside are clipped.
    /// Both images must have the same depth and colorspace.
    ///
    /// # Arguments
    /// - image: The image to draw. It is only read, never copied or changed.
    /// - method: How the two are combined, `CompositeMethod.Over` by default
    /// - x, y: Where the top left corner of `image` goes
    /// - gravity: Place `image` by gravity instead of `x` and `y`
    #[pyo3(signature = (
        image,
        method = CompositeMethod::Over,
        x = 0,
        y = 0,
        gravity = None,
        in_place = false
    ))]
    pub fn composite(
        &mut self, image: &Image, method: CompositeMethod, x: usize, y: usize,
        gravity: Option<Gravity>, in_place: bool
    ) -> PyResult<Option<Image>> {
        let filter = match gravity {
            Some(g) => Composite::new_gravity(method.to_composite(), g.to_gravity()),
            None => Composite::new(method.to_composite(), (x, y))
        };
        apply(self, in_place, |dest| {
            filter
                .composite(&image.image, dest)
                .map_err(|e| op_error("Composite", e))
        })
    }

    /// Recolor the image with a Hald color lookup table
    ///
    /// # Arguments
    /// - clut: The Hald CLUT image. It must be square with a side that is a perfect
    ///   cube, e.g. 512x512 for a level-8 CLUT.
    #[pyo3(signature = (clut, in_place = false))]
    pub fn hald_clut(&mut self, clut: &Image, in_place: bool) -> PyResult<Option<Image>> {
        let target = self.image.clone();
        let result = exec_multiple(&HaldClut::new(), vec![target, clut.image.clone()])?;
        apply(self, in_place, |image| {
            *image = result;
            Ok(())
        })
    }

    /// Join this image and others side by side or top to bottom
    ///
    /// All images must have the same depth and colorspace.
    ///
    /// # Arguments
    /// - images: An image, or a list of images, to place after this one
    /// - direction: `JoinDirection.Horizontal` (default) or `JoinDirection.Vertical`
    #[pyo3(signature = (images, direction = JoinDirection::Horizontal, in_place = false))]
    pub fn append(
        &mut self, images: Images<'_>, direction: JoinDirection, in_place: bool
    ) -> PyResult<Option<Image>> {
        let mut all = vec![self.image.clone()];
        all.extend(images.cloned());
        let result = exec_multiple(&Append::new(direction.to_append()), all)?;
        apply(self, in_place, |image| {
            *image = result;
            Ok(())
        })
    }

    /// Like `append`, but with a gap or an overlap between the images
    ///
    /// # Arguments
    /// - images: An image, or a list of images, to place after this one
    /// - direction: `JoinDirection.Horizontal` (default) or `JoinDirection.Vertical`
    /// - offset: Pixels between images; negative values overlap them
    #[pyo3(signature = (images, direction = JoinDirection::Horizontal, offset = 0, in_place = false))]
    pub fn smush(
        &mut self, images: Images<'_>, direction: JoinDirection, offset: i32, in_place: bool
    ) -> PyResult<Option<Image>> {
        let mut all = vec![self.image.clone()];
        all.extend(images.cloned());
        let result = exec_multiple(&Smush::new(direction.to_smush(), offset), all)?;
        apply(self, in_place, |image| {
            *image = result;
            Ok(())
        })
    }

    /// Structural similarity (SSIM) between this image and another
    ///
    /// # Returns
    /// The mean SSIM over all channels; `1.0` means the images are identical.
    /// Both images must have the same dimensions.
    pub fn ssim(&self, other: &Image) -> PyResult<f32> {
        zune_imageprocs::ssim::ssim(&self.image, &other.image)
            .map(|(_, mean)| mean)
            .map_err(|e| op_error("SSIM", e))
    }

    /// Transform an image with an `AffineTransform`. The canvas grows to hold the result
    ///
    /// # Arguments
    /// - transform: E.g. `AffineTransform.rotation(30) @ AffineTransform.scale(2, 2)`
    /// - in_place: Whether to perform the operation in-place or to clone and return a copy
    #[pyo3(signature = (transform, in_place = false))]
    pub fn transform(
        &mut self, transform: AffineTransform, in_place: bool
    ) -> PyResult<Option<Image>> {
        exec_filter(self, transform.transform, in_place)
    }

    /// The format the image was decoded from, `ImageFormat.Unknown` if it wasn't
    pub fn format(&self) -> ImageFormat {
        let format = self.image.metadata().image_format();
        format.map_or(ImageFormat::Unknown, ImageFormat::from)
    }

    /// The number of channels
    pub fn channels(&self) -> usize {
        self.image.colorspace().num_components()
    }

    /// How many bits a sample had in the file, such as 10 or 12, if that is known.
    /// Samples of the image always use the full range of its depth
    pub fn source_bits(&self) -> Option<u8> {
        self.image.metadata().source_bits()
    }

    /// Whether the color channels are multiplied by alpha
    pub fn is_premultiplied(&self) -> bool {
        self.image.metadata().is_premultiplied_alpha()
    }

    /// The EXIF orientation, 1 to 8, if there is one. `auto_orient` applies it
    pub fn orientation(&self) -> Option<u8> {
        self.image.metadata().orientation()
    }

    /// The EXIF fields as text, by tag name, e.g. `{"ExposureTime": "1/200 s"}`
    pub fn exif<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let fields = PyDict::new(py);
        for (tag, value) in self.image.metadata().exif_strings() {
            fields.set_item(tag, value)?;
        }
        Ok(fields)
    }

    /// One frame of an animation as a still image
    ///
    /// # Arguments
    /// - index: The index of the frame, from 0
    pub fn frame(&self, index: usize) -> PyResult<Image> {
        let frame = self.image.frames_ref().get(index).ok_or_else(|| {
            let frames = self.image.frames_len();
            PyIndexError::new_err(format!("there is no frame {index}, the image has {frames}"))
        })?;
        let (width, height) = self.image.dimensions();
        let mut image = ZImage::new_frames(
            vec![frame.clone()],
            self.image.depth(),
            width,
            height,
            self.image.colorspace()
        );
        *image.metadata_mut() = self.image.metadata().clone();
        image.metadata_mut().set_loop_count(None);
        Ok(Image::new(image))
    }

    /// Every frame of an animation as a list of still images
    pub fn frames(&self) -> PyResult<Vec<Image>> {
        (0..self.image.frames_len()).map(|i| self.frame(i)).collect()
    }

    /// How long each frame is displayed, as `(numerator, denominator)` in seconds
    pub fn frame_delays(&self) -> Vec<(usize, usize)> {
        let frames = self.image.frames_ref().iter();
        frames.map(|f| (f.numerator(), f.denominator())).collect()
    }

    /// Set how long frames are displayed
    ///
    /// # Arguments
    /// - delays: In seconds, as a number or a `(numerator, denominator)` tuple. One for every
    ///   frame, or a list with one per frame
    pub fn set_frame_delays(&mut self, delays: Delays) -> PyResult<()> {
        let delays = delays.for_frames(self.image.frames_len())?;
        for (frame, (numerator, denominator)) in self.image.frames_mut().iter_mut().zip(delays) {
            frame.set_duration(numerator, denominator);
        }
        Ok(())
    }

    /// How many times an animation plays, 0 for forever, or `None` if the file didn't say
    pub fn loop_count(&self) -> Option<u32> {
        self.image.metadata().loop_count()
    }

    /// Set how many times an animation plays, 0 for forever
    pub fn set_loop_count(&mut self, loop_count: Option<u32>) {
        self.image.metadata_mut().set_loop_count(loop_count);
    }

    /// Create an animation from still images
    ///
    /// # Arguments
    /// - images: The frames, of the same size, depth and colorspace. The first frame is used of
    ///   images that are themselves animated
    /// - delays: See `set_frame_delays`, a tenth of a second by default
    /// - loop_count: How many times to play it, 0 (the default) for forever
    #[staticmethod]
    #[pyo3(signature = (images, delays = Delays::All(Delay::Fraction((1, 10))), loop_count = 0))]
    pub fn from_frames(
        images: Vec<PyRef<'_, Image>>, delays: Delays, loop_count: u32
    ) -> PyResult<Image> {
        let Some(first) = images.first() else {
            return Err(PyValueError::new_err("from_frames needs at least one image"));
        };
        let mut animation = first.frame(0)?;
        for image in &images[1..] {
            let (size, colorspace) = (image.image.dimensions(), image.image.colorspace());
            if (size, colorspace) != (first.image.dimensions(), first.image.colorspace()) {
                return Err(PyValueError::new_err(
                    "the images differ in dimensions or colorspace"
                ));
            }
            animation
                .image
                .push_frame(image.image.frames_ref()[0].clone())
                .map_err(|e| op_error("from_frames", e))?;
        }
        animation.set_frame_delays(delays)?;
        animation.set_loop_count(Some(loop_count));
        Ok(animation)
    }
}

#[allow(clippy::cast_possible_truncation)]
fn convert_2d<T: Element + 'static>(numpy: &Bound<'_, PyArray2<T>>) -> PyResult<ZImage> {
    let dims = numpy.shape();
    if TypeId::of::<T>() == TypeId::of::<u8>() {
        let downcasted: &Bound<'_, PyArray2<u8>> = numpy.cast()?;
        let dc = downcasted.try_readonly()?;
        let bytes = dc.as_slice()?;
        return Ok(ZImage::from_u8(bytes, dims[1], dims[0], ZColorSpace::Luma));
    }
    if TypeId::of::<T>() == TypeId::of::<u16>() {
        let downcasted: &Bound<'_, PyArray2<u16>> = numpy.cast()?;
        let dc = downcasted.try_readonly()?;
        let bytes = dc.as_slice()?;
        return Ok(ZImage::from_u16(bytes, dims[1], dims[0], ZColorSpace::Luma));
    }
    if TypeId::of::<T>() == TypeId::of::<f32>() {
        let downcasted: &Bound<'_, PyArray2<f32>> = numpy.cast()?;

        let dc = downcasted.try_readonly()?;
        let bytes = dc.as_slice()?;
        return Ok(ZImage::from_f32(bytes, dims[1], dims[0], ZColorSpace::Luma));
    }
    if TypeId::of::<T>() == TypeId::of::<f64>() {
        warn!("The library doesn't natively support f64, the data will be converted to f32");
        let downcasted: &Bound<'_, PyArray2<f64>> = numpy.cast()?;

        let dc = downcasted.try_readonly()?;
        let bytes = dc
            .as_slice()?
            .iter()
            .map(|x| *x as f32)
            .collect::<Vec<f32>>();
        return Ok(ZImage::from_f32(
            &bytes,
            dims[1],
            dims[0],
            ZColorSpace::Luma
        ));
    }
    Err(PyErr::new::<PyException, _>(format!(
        "The type {:?} is not supported supported types are u16,u8, and f32  (the types f64 is converted to f32)",
        numpy.dtype()
    )))
}

#[allow(clippy::cast_possible_truncation)]
pub fn convert_3d<T: Element + 'static>(
    numpy: &Bound<'_, PyArray3<T>>, suggested_colorspace: Option<ColorSpace>
) -> PyResult<ZImage> {
    let dims = numpy.shape();
    let mut expected_colorspace: ZColorSpace = match dims[2] {
        1 => ZColorSpace::Luma,
        2 => ZColorSpace::LumaA,
        3 => ZColorSpace::RGB,
        4 => ZColorSpace::RGBA,
        n => match u32::try_from(n).ok().and_then(NonZeroU32::new) {
            Some(bands) => ZColorSpace::MultiBand(bands),
            None => {
                return Err(PyErr::new::<PyException, _>(format!(
                    "An image cannot have {n} channels"
                )))
            }
        }
    };
    if let Some(ColorSpace::MultiBand) = suggested_colorspace {
        // channels without a meaning, also when there are 4 or fewer
        if let Some(bands) = u32::try_from(dims[2]).ok().and_then(NonZeroU32::new) {
            expected_colorspace = ZColorSpace::MultiBand(bands);
        }
    } else if let Some(x) = suggested_colorspace {
        let c: ZColorSpace = x.to_colorspace();
        if c.num_components() != dims[2] {
            return Err(PyErr::new::<PyException, _>(format!(
                "The specified colorspace {:?} does not match the elements in the third dimension, expected a shape of ({},{},{}) for {:?} but found ({},{},{})", c,
                dims[1], dims[0], c.num_components(), c, dims[0], dims[1], dims[2]
            )));
        }
        expected_colorspace = c;
    }

    if TypeId::of::<T>() == TypeId::of::<u8>() {
        let downcasted: &Bound<'_, PyArray3<u8>> = numpy.cast()?;
        let dc = downcasted.try_readonly()?;
        let bytes = dc.as_slice()?;
        return Ok(ZImage::from_u8(
            bytes,
            dims[1],
            dims[0],
            expected_colorspace
        ));
    }
    if TypeId::of::<T>() == TypeId::of::<u16>() {
        let downcasted: &Bound<'_, PyArray3<u16>> = numpy.cast()?;
        let dc = downcasted.try_readonly()?;
        let bytes = dc.as_slice()?;
        return Ok(ZImage::from_u16(
            bytes,
            dims[1],
            dims[0],
            expected_colorspace
        ));
    }
    if TypeId::of::<T>() == TypeId::of::<f32>() {
        let downcasted: &Bound<'_, PyArray3<f32>> = numpy.cast()?;

        let dc = downcasted.try_readonly()?;
        let bytes = dc.as_slice()?;
        return Ok(ZImage::from_f32(
            bytes,
            dims[1],
            dims[0],
            expected_colorspace
        ));
    }
    if TypeId::of::<T>() == TypeId::of::<f64>() {
        warn!("The library doesn't natively support f64, the data will be converted to f32");
        let downcasted: &Bound<'_, PyArray3<f64>> = numpy.cast()?;

        let dc = downcasted.try_readonly()?;
        let bytes = dc
            .as_slice()?
            .iter()
            .map(|x| *x as f32)
            .collect::<Vec<f32>>();
        return Ok(ZImage::from_f32(
            &bytes,
            dims[1],
            dims[0],
            expected_colorspace
        ));
    }

    Err(PyErr::new::<PyException, _>(format!(
        "The type {:?} is not supported supported types are u16,u8, and f32  (the types f64 is converted to f32)",
        numpy.dtype()
    )))
}

/// Convert a numpy array into an image.
///
/// The elements in the numpy array are treated as pixels
///
///
/// The numpy array can be a 2 dimensional array for which the image will be treated as grayscale/luma
/// or a three dimensional array for which the image colorspace is determined by the dimensions of the third axis
///
/// The array is expected to be contiguous and the array should not be mutably borrowed from the size
///  
/// Floating pont data is expected to be in the range [0.0-1.0]
///
/// # Supported types
/// - `float32`,`uint8`,`uint16` - Data is ingested as is
///  - float64` - Image is converted into f32 type
/// - `uint32`  - Image is converted into u16 type using a saturating cast
pub fn from_numpy(
    array: &Bound<'_, PyUntypedArray>, colorspace: Option<ColorSpace>
) -> PyResult<Image> {
    return Python::attach::<_, PyResult<Image>>(|py| {
        let d_type = array.dtype();
        let dims = array.ndim();
        if dims == 2 {
            if d_type.is_equiv_to(&dtype::<u8>(py)) {
                let c: &Bound<'_, PyArray2<u8>> = array.cast()?;
                // single dimension
                return Ok(Image {
                    image: convert_2d(c)?
                });
            }
            if d_type.is_equiv_to(&dtype::<u16>(py)) {
                let c: &Bound<'_, PyArray2<u16>> = array.cast()?;
                // single dimension
                return Ok(Image {
                    image: convert_2d(c)?
                });
            }
            if d_type.is_equiv_to(&dtype::<f32>(py)) {
                let c: &Bound<'_, PyArray2<f32>> = array.cast()?;
                // single dimension
                return Ok(Image {
                    image: convert_2d(c)?
                });
            }
            if d_type.is_equiv_to(&dtype::<f64>(py)) {
                let c: &Bound<'_, PyArray2<f64>> = array.cast()?;
                // single dimension
                return Ok(Image {
                    image: convert_2d(c)?
                });
            }
            if d_type.is_equiv_to(&dtype::<u32>(py)) {
                let c: &Bound<'_, PyArray2<u32>> = array.cast()?;
                // single dimension
                return Ok(Image {
                    image: convert_2d(c)?
                });
            }
        }

        if dims == 3 {
            if d_type.is_equiv_to(&dtype::<u8>(py)) {
                let c: &Bound<'_, PyArray3<u8>> = array.cast()?;
                // single dimension
                return Ok(Image {
                    image: convert_3d(c, colorspace)?
                });
            }
            if d_type.is_equiv_to(&dtype::<u16>(py)) {
                let c: &Bound<'_, PyArray3<u16>> = array.cast()?;
                // single dimension
                return Ok(Image {
                    image: convert_3d(c, colorspace)?
                });
            }
            if d_type.is_equiv_to(&dtype::<f32>(py)) {
                let c: &Bound<'_, PyArray3<f32>> = array.cast()?;
                // single dimension
                return Ok(Image {
                    image: convert_3d(c, colorspace)?
                });
            }
            if d_type.is_equiv_to(&dtype::<f64>(py)) {
                let c: &Bound<'_, PyArray3<f64>> = array.cast()?;
                // single dimension
                return Ok(Image {
                    image: convert_3d(c, colorspace)?
                });
            }
            if d_type.is_equiv_to(&dtype::<u32>(py)) {
                let c: &Bound<'_, PyArray3<u32>> = array.cast()?;
                // single dimension
                return Ok(Image {
                    image: convert_3d(c, colorspace)?
                });
            }
        }
        Err(PyErr::new::<PyException, _>(format!(
            "Unsupported dimension/dtype  dtype=>{d_type},dimensions=>{dims} consult documentation for supported types"
        )))
    });
}

pub fn decode_image(bytes: &[u8]) -> PyResult<Image> {
    decode_with_options(bytes, ZDecoderOptions::new_fast())
}

fn decode_with_options(bytes: &[u8], options: ZDecoderOptions) -> PyResult<Image> {
    match ZImage::read(ZCursor::new(bytes), options) {
        Ok(result) => Ok(Image::new(result)),
        Err(err) => Err(PyErr::new::<PyException, _>(format!(
            "Error decoding: {err:?}"
        )))
    }
}

impl From<ZImageErrors> for pyo3::PyErr {
    fn from(value: ZImageErrors) -> Self {
        PyErr::new::<PyException, _>(format!("{:?}", value.error))
    }
}
