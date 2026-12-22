/*
 * Copyright (c) 2023.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

use pyo3::{pyclass, pymethods};
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace as ZColorSpace;
use zune_image::codecs::ImageFormat as ZImageFormat;
use zune_image::errors::ImageErrors;
use zune_image::metadata::AlphaState;
use zune_imageprocs::append::AppendDirection;
use zune_imageprocs::color_transform::ColorProfiles;
use zune_imageprocs::composite::{CompositeMethod as ZCompositeMethod, Gravity as ZGravity};
use zune_imageprocs::flip::FlipDirection as ZFlipDirection;
use zune_imageprocs::mirror::MirrorMode as ZMirrorMode;
use zune_imageprocs::pad::PadMethod as ZPadMethod;
use zune_imageprocs::resize::{ResizeDimensions, ResizeMethod as ZResizeMethod};
use zune_imageprocs::smush::SmushDirection;
use zune_imageprocs::spatial_ops::SpatialOperations;
use zune_imageprocs::threshold::ThresholdMethod;
use zune_imageprocs::transfer_curve::{ConversionType, TransferFunction as ZTransferFunction};

#[pyclass]
pub struct ZImageErrors {
    pub(crate) error: zune_image::errors::ImageErrors
}

impl From<ImageErrors> for ZImageErrors {
    fn from(value: ImageErrors) -> Self {
        ZImageErrors { error: value }
    }
}

#[pyclass(from_py_object)]
#[allow(non_camel_case_types)]
#[allow(clippy::upper_case_acronyms)]
#[derive(Copy, Clone)]
pub enum ImageFormat {
    PNG,
    JPEG,
    BMP,
    PPM,
    PSD,
    FarbFeld,
    Qoi,
    JPEG_XL,
    HDR,
    WEBP,
    HEIC,
    JPEG_2000,
    GIF,
    TIFF,
    TGA,
    Unknown
}

impl ImageFormat {
    pub fn to_imageformat(self) -> ZImageFormat {
        match self {
            ImageFormat::PNG => ZImageFormat::PNG,
            ImageFormat::JPEG => ZImageFormat::JPEG,
            ImageFormat::BMP => ZImageFormat::BMP,
            ImageFormat::PPM => ZImageFormat::PPM,
            ImageFormat::PSD => ZImageFormat::PSD,
            ImageFormat::FarbFeld => ZImageFormat::Farbfeld,
            ImageFormat::Qoi => ZImageFormat::QOI,
            ImageFormat::JPEG_XL => ZImageFormat::JPEG_XL,
            ImageFormat::HDR => ZImageFormat::HDR,
            ImageFormat::WEBP => ZImageFormat::WEBP,
            ImageFormat::HEIC => ZImageFormat::HEIC,
            ImageFormat::JPEG_2000 => ZImageFormat::JPEG_2000,
            ImageFormat::GIF => ZImageFormat::GIF,
            ImageFormat::TIFF => ZImageFormat::TIFF,
            ImageFormat::TGA => ZImageFormat::TGA,
            ImageFormat::Unknown => ZImageFormat::Unknown
        }
    }
}

// pymethods take `&self`
#[allow(clippy::trivially_copy_pass_by_ref)]
#[pymethods]
impl ImageFormat {
    /// Return true if an image format has an encoder
    /// otherwise return false
    pub fn has_encoder(&self) -> bool {
        self.to_imageformat().has_encoder()
    }
    /// Return true if an image format has a decoder
    /// otherwise return false
    pub fn has_decoder(&self) -> bool {
        self.to_imageformat().has_decoder()
    }
    /// The format images with a file extension such as `"png"` are saved in, or
    /// `None` if it has no encoder
    #[staticmethod]
    pub fn from_extension(extension: &str) -> Option<ImageFormat> {
        let extension = extension.trim_start_matches('.').to_ascii_lowercase();
        ZImageFormat::encoder_for_extension(extension).map(ImageFormat::from)
    }
}

impl From<ZImageFormat> for ImageFormat {
    fn from(value: ZImageFormat) -> Self {
        match value {
            ZImageFormat::JPEG => ImageFormat::JPEG,
            ZImageFormat::PNG => ImageFormat::PNG,
            ZImageFormat::PPM => ImageFormat::PPM,
            ZImageFormat::PSD => ImageFormat::PSD,
            ZImageFormat::Farbfeld => ImageFormat::FarbFeld,
            ZImageFormat::QOI => ImageFormat::Qoi,
            ZImageFormat::JPEG_XL => ImageFormat::JPEG_XL,
            ZImageFormat::HDR => ImageFormat::HDR,
            ZImageFormat::BMP => ImageFormat::BMP,
            ZImageFormat::WEBP => ImageFormat::WEBP,
            ZImageFormat::HEIC => ImageFormat::HEIC,
            ZImageFormat::JPEG_2000 => ImageFormat::JPEG_2000,
            ZImageFormat::GIF => ImageFormat::GIF,
            ZImageFormat::TIFF => ImageFormat::TIFF,
            ZImageFormat::TGA => ImageFormat::TGA,
            _ => ImageFormat::Unknown
        }
    }
}

#[pyclass(from_py_object)]
#[allow(clippy::upper_case_acronyms)]
#[derive(Copy, Clone)]
pub enum ColorSpace {
    RGB,
    RGBA,
    Luma,
    LumaA,
    Unexposed,
    YCbCr,
    BGR,
    BGRA,
    CMYK,
    Unknown,
    HSL,
    HSV,
    ARGB,
    YCCK,
    /// Any number of channels without a meaning
    MultiBand
}

impl ColorSpace {
    pub(crate) fn to_colorspace(self) -> ZColorSpace {
        match self {
            ColorSpace::RGB => ZColorSpace::RGB,
            ColorSpace::RGBA => ZColorSpace::RGBA,
            ColorSpace::Luma => ZColorSpace::Luma,
            ColorSpace::LumaA => ZColorSpace::LumaA,
            ColorSpace::YCbCr => ZColorSpace::YCbCr,
            ColorSpace::BGR => ZColorSpace::BGR,
            ColorSpace::BGRA => ZColorSpace::BGRA,
            ColorSpace::CMYK => ZColorSpace::CMYK,
            ColorSpace::HSL => ZColorSpace::HSL,
            ColorSpace::HSV => ZColorSpace::HSV,
            ColorSpace::ARGB => ZColorSpace::ARGB,
            ColorSpace::YCCK => ZColorSpace::YCCK,
            // the number of bands is not part of the enum
            ColorSpace::Unexposed | ColorSpace::MultiBand | ColorSpace::Unknown => {
                ZColorSpace::Unknown
            }
        }
    }
}

impl From<ZColorSpace> for ColorSpace {
    fn from(value: ZColorSpace) -> Self {
        match value {
            ZColorSpace::RGB => ColorSpace::RGB,
            ZColorSpace::RGBA => ColorSpace::RGBA,
            ZColorSpace::YCbCr => ColorSpace::YCbCr,
            ZColorSpace::Luma => ColorSpace::Luma,
            ZColorSpace::LumaA => ColorSpace::LumaA,
            ZColorSpace::YCCK => ColorSpace::YCCK,
            ZColorSpace::ARGB => ColorSpace::ARGB,
            ZColorSpace::CMYK => ColorSpace::CMYK,
            ZColorSpace::BGR => ColorSpace::BGR,
            ZColorSpace::BGRA => ColorSpace::BGRA,
            ZColorSpace::HSL => ColorSpace::HSL,
            ZColorSpace::HSV => ColorSpace::HSV,
            ZColorSpace::MultiBand(_) => ColorSpace::MultiBand,
            _ => ColorSpace::Unknown
        }
    }
}

#[pyclass(from_py_object)]
#[derive(Copy, Clone, Debug)]
pub enum ImageDepth {
    U8,
    U16,
    F32,
    Unknown
}

impl ImageDepth {
    pub(crate) fn to_depth(self) -> BitDepth {
        match self {
            ImageDepth::U8 => BitDepth::Eight,
            ImageDepth::U16 => BitDepth::Sixteen,
            ImageDepth::F32 => BitDepth::Float32,
            ImageDepth::Unknown => BitDepth::Unknown
        }
    }
}

impl From<BitDepth> for ImageDepth {
    fn from(value: BitDepth) -> Self {
        match value {
            BitDepth::Eight => ImageDepth::U8,
            BitDepth::Sixteen => ImageDepth::U16,
            BitDepth::Float32 => ImageDepth::F32,
            _ => ImageDepth::Unknown
        }
    }
}

/// Different threshold arguments for the threshold parameter
#[pyclass(from_py_object)]
#[derive(Copy, Clone, Debug)]
pub enum ImageThresholdType {
    Binary,
    BinaryInv,
    ThreshTrunc,
    ThreshToZero
}

impl ImageThresholdType {
    pub(crate) fn to_threshold(self) -> ThresholdMethod {
        match self {
            ImageThresholdType::Binary => ThresholdMethod::Binary,
            ImageThresholdType::BinaryInv => ThresholdMethod::BinaryInv,
            ImageThresholdType::ThreshTrunc => ThresholdMethod::ThreshTrunc,
            ImageThresholdType::ThreshToZero => ThresholdMethod::ThreshToZero
        }
    }
}

#[pyclass(from_py_object)]
#[derive(Copy, Clone)]
pub enum ResizeMethod {
    Lanczos3,
    Lanczos2,
    Bilinear,
    Bicubic,
    CatmullRom,
    Mitchell,
    BSpline,
    Hermite,
    Sinc,
    /// Average the pixels each output pixel covers when shrinking, repeat pixels
    /// when enlarging (ImageMagick's `-scale`)
    Box,
    /// Copy the nearest input pixel, with no averaging (ImageMagick's `-sample`)
    Nearest
}

impl ResizeMethod {
    pub(crate) fn to_resizemethod(self) -> ZResizeMethod {
        match self {
            ResizeMethod::Lanczos3 => ZResizeMethod::Lanczos3,
            ResizeMethod::Lanczos2 => ZResizeMethod::Lanczos2,
            ResizeMethod::Bilinear => ZResizeMethod::Bilinear,
            ResizeMethod::Bicubic => ZResizeMethod::Bicubic,
            ResizeMethod::CatmullRom => ZResizeMethod::CatmullRom,
            ResizeMethod::Mitchell => ZResizeMethod::Mitchell,
            ResizeMethod::BSpline => ZResizeMethod::BSpline,
            ResizeMethod::Hermite => ZResizeMethod::Hermite,
            ResizeMethod::Sinc => ZResizeMethod::Sinc,
            ResizeMethod::Box => ZResizeMethod::Box,
            ResizeMethod::Nearest => ZResizeMethod::Nearest
        }
    }
}

/// How `Image.resize` fits the image into the width and height it is given
#[pyclass(from_py_object)]
#[derive(Copy, Clone, Debug)]
pub enum ResizeFit {
    /// Exactly the given width and height, ignoring the aspect ratio
    Exact,
    /// As large as fits inside the box, keeping the aspect ratio
    FitWithin,
    /// As small as covers the whole box, keeping the aspect ratio
    Fill,
    /// Like `FitWithin`, but only ever shrinks
    ShrinkToFit,
    /// Like `FitWithin`, but only ever enlarges
    EnlargeToFit,
    /// Width and height are percentages of the current size
    Percentage,
    /// The width is the number of pixels in total, keeping the aspect ratio. The
    /// height is ignored and can be left out
    Area
}

impl ResizeFit {
    pub(crate) fn to_dimensions(self, width: usize, height: usize) -> ResizeDimensions {
        match self {
            ResizeFit::Exact => ResizeDimensions::Exact(width, height),
            ResizeFit::FitWithin => ResizeDimensions::FitWithin(width, height),
            ResizeFit::Fill => ResizeDimensions::Fill(width, height),
            ResizeFit::ShrinkToFit => ResizeDimensions::ShrinkToFit(width, height),
            ResizeFit::EnlargeToFit => ResizeDimensions::EnlargeToFit(width, height),
            ResizeFit::Percentage => ResizeDimensions::Percentage(width, height),
            ResizeFit::Area => ResizeDimensions::Area(width)
        }
    }
}

/// Directions for `Image.flip`
#[pyclass(from_py_object)]
#[derive(Copy, Clone, Debug)]
pub enum FlipDirection {
    /// Mirror left to right
    Horizontal,
    /// Mirror top to bottom
    Vertical,
    /// Both, which is a 180 degree rotation
    Rotate180
}

impl FlipDirection {
    pub(crate) fn to_flip(self) -> ZFlipDirection {
        match self {
            FlipDirection::Horizontal => ZFlipDirection::Horizontal,
            FlipDirection::Vertical => ZFlipDirection::Vertical,
            FlipDirection::Rotate180 => ZFlipDirection::Rotate180
        }
    }
}

/// Which half `Image.mirror` keeps and reflects onto the other half
#[pyclass(from_py_object)]
#[derive(Copy, Clone, Debug)]
pub enum MirrorMode {
    /// Keep the top half
    North,
    /// Keep the bottom half
    South,
    /// Keep the right half
    East,
    /// Keep the left half
    West
}

impl MirrorMode {
    pub(crate) fn to_mirror(self) -> ZMirrorMode {
        match self {
            MirrorMode::North => ZMirrorMode::North,
            MirrorMode::South => ZMirrorMode::South,
            MirrorMode::East => ZMirrorMode::East,
            MirrorMode::West => ZMirrorMode::West
        }
    }
}

/// How `Image.composite` combines the source with the image
#[pyclass(from_py_object)]
#[derive(Copy, Clone, Debug)]
pub enum CompositeMethod {
    /// Source over the image, blended by the source alpha
    Over,
    /// Replace the image with the source
    Src,
    /// Keep the image unchanged
    Dst,
    /// Keep the image only where the source is present (needs alpha)
    DstIn,
    /// Keep the image only where the source is absent (needs alpha)
    DstOut,
    /// Keep the source only where the image is present (needs alpha)
    SrcIn,
    /// Keep the source only where the image is absent (needs alpha)
    SrcOut,
    /// Keep the source and the image where they do not overlap (needs alpha)
    Xor,
    /// Multiply the two, which darkens
    Multiply,
    /// Inverse of multiply, which lightens
    Screen,
    /// Clear the image where the source lies
    Clear,
    /// The source on top, only where the image is
    SrcAtop,
    /// The image over the source
    DstOver,
    /// The image on top, only where the source is
    DstAtop,
    /// Add the two, clamping at white
    Add,
    /// Add as much of the source as the image has transparency for
    Saturate,
    /// Multiply or screen, depending on the image
    Overlay,
    /// The darker of the two
    Darken,
    /// The lighter of the two
    Lighten,
    /// Brighten the image to reflect the source
    ColorDodge,
    /// Darken the image to reflect the source
    ColorBurn,
    /// Multiply or screen, depending on the source
    HardLight,
    /// A softer hard light
    SoftLight,
    /// The absolute difference
    Difference,
    /// Like difference, with lower contrast
    Exclusion
}

impl CompositeMethod {
    pub(crate) fn to_composite(self) -> ZCompositeMethod {
        match self {
            CompositeMethod::Over => ZCompositeMethod::Over,
            CompositeMethod::Src => ZCompositeMethod::Src,
            CompositeMethod::Dst => ZCompositeMethod::Dst,
            CompositeMethod::DstIn => ZCompositeMethod::DstIn,
            CompositeMethod::DstOut => ZCompositeMethod::DstOut,
            CompositeMethod::SrcIn => ZCompositeMethod::SrcIn,
            CompositeMethod::SrcOut => ZCompositeMethod::SrcOut,
            CompositeMethod::Xor => ZCompositeMethod::Xor,
            CompositeMethod::Multiply => ZCompositeMethod::Multiply,
            CompositeMethod::Screen => ZCompositeMethod::Screen,
            CompositeMethod::Clear => ZCompositeMethod::Clear,
            CompositeMethod::SrcAtop => ZCompositeMethod::SrcAtop,
            CompositeMethod::DstOver => ZCompositeMethod::DstOver,
            CompositeMethod::DstAtop => ZCompositeMethod::DstAtop,
            CompositeMethod::Add => ZCompositeMethod::Add,
            CompositeMethod::Saturate => ZCompositeMethod::Saturate,
            CompositeMethod::Overlay => ZCompositeMethod::Overlay,
            CompositeMethod::Darken => ZCompositeMethod::Darken,
            CompositeMethod::Lighten => ZCompositeMethod::Lighten,
            CompositeMethod::ColorDodge => ZCompositeMethod::ColorDodge,
            CompositeMethod::ColorBurn => ZCompositeMethod::ColorBurn,
            CompositeMethod::HardLight => ZCompositeMethod::HardLight,
            CompositeMethod::SoftLight => ZCompositeMethod::SoftLight,
            CompositeMethod::Difference => ZCompositeMethod::Difference,
            CompositeMethod::Exclusion => ZCompositeMethod::Exclusion
        }
    }
}

/// Where `Image.composite` places the source
#[pyclass(from_py_object)]
#[derive(Copy, Clone, Debug)]
pub enum Gravity {
    Center,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight
}

impl Gravity {
    pub(crate) fn to_gravity(self) -> ZGravity {
        match self {
            Gravity::Center => ZGravity::Center,
            Gravity::TopLeft => ZGravity::TopLeft,
            Gravity::TopRight => ZGravity::TopRight,
            Gravity::BottomLeft => ZGravity::BottomLeft,
            Gravity::BottomRight => ZGravity::BottomRight
        }
    }
}

/// What `Image.pad` fills the new border with
#[pyclass(from_py_object)]
#[derive(Copy, Clone, Debug)]
pub enum PadMethod {
    /// A constant color, given by `fill`
    Constant,
    /// Repeat the pixels at the edge of the image
    Replicate
}

impl PadMethod {
    pub(crate) fn to_pad(self) -> ZPadMethod {
        match self {
            PadMethod::Constant => ZPadMethod::Constant,
            PadMethod::Replicate => ZPadMethod::Replicate
        }
    }
}

/// The statistic `Image.spatial` computes over each pixel's neighbourhood
#[pyclass(from_py_object)]
#[derive(Copy, Clone, Debug)]
pub enum SpatialOperation {
    /// Michelson contrast, `(max - min) / (max + min)`
    Contrast,
    /// Largest value (dilation)
    Maximum,
    /// `max - min`
    Gradient,
    /// Smallest value (erosion)
    Minimum,
    /// Average value
    Mean
}

impl SpatialOperation {
    pub(crate) fn to_spatial(self) -> SpatialOperations {
        match self {
            SpatialOperation::Contrast => SpatialOperations::Contrast,
            SpatialOperation::Maximum => SpatialOperations::Maximum,
            SpatialOperation::Gradient => SpatialOperations::Gradient,
            SpatialOperation::Minimum => SpatialOperations::Minimum,
            SpatialOperation::Mean => SpatialOperations::Mean
        }
    }
}

/// Transfer functions for `Image.transfer_curve`
#[pyclass(from_py_object)]
#[allow(clippy::upper_case_acronyms)]
#[derive(Copy, Clone, Debug)]
pub enum TransferFunction {
    Srgb,
    Rec709,
    Gamma2p2,
    Gamma2p8,
    Smpte428,
    Log100,
    Log100Sqrt10,
    Bt1361,
    Smpte240,
    Iec61966,
    Linear,
    /// Perceptual quantizer (SMPTE ST 2084), used by HDR10
    PQ,
    /// Hybrid log-gamma (ARIB STD-B67)
    HLG
}

impl TransferFunction {
    pub(crate) fn to_transfer(self) -> ZTransferFunction {
        match self {
            TransferFunction::Srgb => ZTransferFunction::Srgb,
            TransferFunction::Rec709 => ZTransferFunction::Rec709,
            TransferFunction::Gamma2p2 => ZTransferFunction::Gamma2p2,
            TransferFunction::Gamma2p8 => ZTransferFunction::Gamma2p8,
            TransferFunction::Smpte428 => ZTransferFunction::Smpte428,
            TransferFunction::Log100 => ZTransferFunction::Log100,
            TransferFunction::Log100Sqrt10 => ZTransferFunction::Log100Sqrt10,
            TransferFunction::Bt1361 => ZTransferFunction::Bt1361,
            TransferFunction::Smpte240 => ZTransferFunction::Smpte240,
            TransferFunction::Iec61966 => ZTransferFunction::Iec61966,
            TransferFunction::Linear => ZTransferFunction::Linear,
            TransferFunction::PQ => ZTransferFunction::PQ,
            TransferFunction::HLG => ZTransferFunction::HLG
        }
    }
}

/// Which way `Image.transfer_curve` converts
#[pyclass(from_py_object)]
#[derive(Copy, Clone, Debug)]
pub enum TransferDirection {
    /// Decode gamma-encoded samples to linear light
    GammaToLinear,
    /// Encode linear-light samples with the transfer function
    LinearToGamma
}

impl TransferDirection {
    pub(crate) fn to_conversion(self) -> ConversionType {
        match self {
            TransferDirection::GammaToLinear => ConversionType::GammaToLinear,
            TransferDirection::LinearToGamma => ConversionType::LinearToGamma
        }
    }
}

/// Built-in color profiles for `Image.color_transform`
#[pyclass(from_py_object)]
#[allow(non_camel_case_types)]
#[derive(Copy, Clone, Debug)]
pub enum ColorProfile {
    /// sRGB (IEC 61966-2-1)
    sRGB,
    /// Adobe RGB (1998)
    AdobeRgb,
    DisplayP3,
    /// ITU-R BT.2020
    Bt2020,
    /// DCI-P3 (digital cinema)
    DciP3,
    /// Display P3 with the PQ transfer function
    DisplayP3PQ,
    /// ACEScg, linear
    ACEScgLinear,
    /// CIE L*a*b*
    LAB
}

impl ColorProfile {
    pub(crate) fn to_profile(self) -> ColorProfiles {
        match self {
            ColorProfile::sRGB => ColorProfiles::sRGB,
            ColorProfile::AdobeRgb => ColorProfiles::AdobeRgb,
            ColorProfile::DisplayP3 => ColorProfiles::DisplayP3,
            ColorProfile::Bt2020 => ColorProfiles::Bt2020,
            ColorProfile::DciP3 => ColorProfiles::DciP3,
            ColorProfile::DisplayP3PQ => ColorProfiles::DisplayP3PQ,
            ColorProfile::ACEScgLinear => ColorProfiles::ACEScgLinear,
            ColorProfile::LAB => ColorProfiles::LAB
        }
    }
}

/// The axis `Image.append` and `Image.smush` join images along
#[pyclass(from_py_object)]
#[derive(Copy, Clone, Debug)]
pub enum JoinDirection {
    /// Side by side, left to right
    Horizontal,
    /// Top to bottom
    Vertical
}

impl JoinDirection {
    pub(crate) fn to_append(self) -> AppendDirection {
        match self {
            JoinDirection::Horizontal => AppendDirection::Horizontal,
            JoinDirection::Vertical => AppendDirection::Vertical
        }
    }
    pub(crate) fn to_smush(self) -> SmushDirection {
        match self {
            JoinDirection::Horizontal => SmushDirection::Horizontal,
            JoinDirection::Vertical => SmushDirection::Vertical
        }
    }
}

/// Alpha states, used by `Image.premultiply_alpha`
pub(crate) fn alpha_state(premultiply: bool) -> AlphaState {
    if premultiply {
        AlphaState::PreMultiplied
    } else {
        AlphaState::NonPreMultiplied
    }
}
