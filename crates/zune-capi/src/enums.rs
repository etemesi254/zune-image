// C code creates most of the variants, the library only reads them
#![allow(dead_code)]

use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_core::options::{JpegScale, PngCompression};
use zune_image::codecs::ImageFormat;
use zune_imageprocs::append::AppendDirection;
use zune_imageprocs::color_transform::ColorProfiles;
use zune_imageprocs::composite::{CompositeMethod, Gravity};
use zune_imageprocs::flip::FlipDirection;
use zune_imageprocs::mirror::MirrorMode;
use zune_imageprocs::pad::PadMethod;
use zune_imageprocs::resize::{ResizeDimensions, ResizeMethod};
use zune_imageprocs::smush::SmushDirection;
use zune_imageprocs::spatial_ops::SpatialOperations;
use zune_imageprocs::threshold::ThresholdMethod;
use zune_imageprocs::transfer_curve::{ConversionType, TransferFunction};

/// Various image formats that are supported by the library
/// in one way or another
///
/// Some of them have partial support, i.e there is only a decoder bundled in
/// while others have full support
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
#[repr(C)]
#[allow(non_camel_case_types)]
#[allow(clippy::upper_case_acronyms)]
pub enum ZImageFormat {
    /// Any unknown format
    ZilUnknownFormat = 0,
    /// Joint Photographic Experts Group
    ZilJPEG,
    /// Portable Network Graphics
    ZilPNG,
    /// Portable Pixel Map image
    ZilPPM,
    /// Photoshop PSD component
    ZilPSD,
    /// Farbfeld format
    ZilFarbfeld,
    /// Quite Okay Image
    ZilQOI,
    /// JPEG XL, new format
    ZilJPEG_XL,
    /// Radiance HDR decoder
    ZilHDR,
    /// Windows Bitmap Files
    ZilBMP,
    /// Graphics Interchange Format
    ZilGIF,
    /// Tag Image File Format
    ZilTIFF,
    /// Truevision TGA
    ZilTGA,
    /// Google WebP
    ZilWEBP,
    /// Apple HEIC/HEIF, can only be decoded
    ZilHEIC,
    /// JPEG 2000, can only be decoded
    ZilJPEG_2000,
}

impl ZImageFormat {
    /// Convert back to rust image format
    pub fn to_format(self) -> ImageFormat {
        match self {
            ZImageFormat::ZilJPEG => ImageFormat::JPEG,
            ZImageFormat::ZilPNG => ImageFormat::PNG,
            ZImageFormat::ZilPPM => ImageFormat::PPM,
            ZImageFormat::ZilPSD => ImageFormat::PSD,
            ZImageFormat::ZilFarbfeld => ImageFormat::Farbfeld,
            ZImageFormat::ZilQOI => ImageFormat::QOI,
            ZImageFormat::ZilJPEG_XL => ImageFormat::JPEG_XL,
            ZImageFormat::ZilHDR => ImageFormat::HDR,
            ZImageFormat::ZilBMP => ImageFormat::BMP,
            ZImageFormat::ZilGIF => ImageFormat::GIF,
            ZImageFormat::ZilTIFF => ImageFormat::TIFF,
            ZImageFormat::ZilTGA => ImageFormat::TGA,
            ZImageFormat::ZilWEBP => ImageFormat::WEBP,
            ZImageFormat::ZilHEIC => ImageFormat::HEIC,
            ZImageFormat::ZilJPEG_2000 => ImageFormat::JPEG_2000,
            _ => ImageFormat::Unknown,
        }
    }
}
impl From<ImageFormat> for ZImageFormat {
    fn from(value: ImageFormat) -> Self {
        match value {
            ImageFormat::JPEG => ZImageFormat::ZilJPEG,
            ImageFormat::PNG => ZImageFormat::ZilPNG,
            ImageFormat::PPM => ZImageFormat::ZilPPM,
            ImageFormat::PSD => ZImageFormat::ZilPSD,
            ImageFormat::Farbfeld => ZImageFormat::ZilFarbfeld,
            ImageFormat::QOI => ZImageFormat::ZilQOI,
            ImageFormat::JPEG_XL => ZImageFormat::ZilJPEG_XL,
            ImageFormat::HDR => ZImageFormat::ZilHDR,
            ImageFormat::BMP => ZImageFormat::ZilBMP,
            ImageFormat::GIF => ZImageFormat::ZilGIF,
            ImageFormat::TIFF => ZImageFormat::ZilTIFF,
            ImageFormat::TGA => ZImageFormat::ZilTGA,
            ImageFormat::WEBP => ZImageFormat::ZilWEBP,
            ImageFormat::HEIC => ZImageFormat::ZilHEIC,
            ImageFormat::JPEG_2000 => ZImageFormat::ZilJPEG_2000,
            _ => ZImageFormat::ZilUnknownFormat,
        }
    }
}

/// Image depth information
///
/// This enum gives information about image depths
///
/// The image depths also give you the information for
/// which we represent image pixels
///
/// U8  -> 8 bit depth, image is represented as uint8_t (unsigned char)
/// U16 -> 16 bit depth, image is represented as uint16_t ( unsigned short)
/// F32  -> using float32, image is represented as float
#[repr(C)]
#[derive(Copy, Clone)]
#[allow(clippy::upper_case_acronyms)]
pub enum ZImageDepth {
    /// Image depth is unknown
    ZilUnknownDepth = 0,
    ///8-bit images
    ZilU8 = 1,
    /// 16 bit images
    ZilU16 = 2,
    /// Float 32 images   
    ZilF32 = 4,
}

impl ZImageDepth {
    pub(crate) fn to_depth(self) -> BitDepth {
        match self {
            ZImageDepth::ZilUnknownDepth => BitDepth::Unknown,
            ZImageDepth::ZilU8 => BitDepth::Eight,
            ZImageDepth::ZilU16 => BitDepth::Sixteen,
            ZImageDepth::ZilF32 => BitDepth::Float32,
        }
    }
}
impl From<BitDepth> for ZImageDepth {
    fn from(value: BitDepth) -> Self {
        match value {
            BitDepth::Eight => ZImageDepth::ZilU8,
            BitDepth::Sixteen => ZImageDepth::ZilU16,
            BitDepth::Float32 => ZImageDepth::ZilF32,
            _ => ZImageDepth::ZilUnknownDepth,
        }
    }
}
#[derive(Copy, Clone)]
#[repr(C)]
#[allow(clippy::upper_case_acronyms)]
pub enum ZImageColorspace {
    /// Unknown image colorspace
    ZilUnknownColorspace = 0,
    /// Red, Green , Blue
    ZilRGB,
    /// Red, Green, Blue, Alpha
    ZilRGBA,
    /// YUV colorspace
    ZilYCbCr,
    /// Grayscale colorspace
    ZilLuma,
    /// Grayscale with alpha colorspace
    ZilLumaA,
    ZilYCCK,
    /// Cyan , Magenta, Yellow, Black
    ZilCMYK,
    /// Blue, Green, Red
    ZilBGR,
    /// Blue, Green, Red, Alpha
    ZilBGRA,
    /// Alpha, Blue Green, Red
    ZilARGB,
    /// Hue, Saturation, Lightness,
    ZilHSL,
    /// Hue, Saturation, Value
    ZilHSV,
    /// Any number of channels without a meaning, use `zil_zimg_channels` to get
    /// how many and `zil_zimg_from_bands` to create such an image
    ZilMultiBand = 254,
}

impl ZImageColorspace {
    pub fn to_colorspace(self) -> ColorSpace {
        match self {
            Self::ZilRGB => ColorSpace::RGB,
            Self::ZilRGBA => ColorSpace::RGBA,
            Self::ZilYCbCr => ColorSpace::YCbCr,
            Self::ZilLuma => ColorSpace::Luma,
            Self::ZilLumaA => ColorSpace::LumaA,
            Self::ZilYCCK => ColorSpace::YCCK,
            Self::ZilCMYK => ColorSpace::CMYK,
            Self::ZilBGR => ColorSpace::BGR,
            Self::ZilBGRA => ColorSpace::BGRA,
            Self::ZilARGB => ColorSpace::ARGB,
            Self::ZilHSL => ColorSpace::HSL,
            Self::ZilHSV => ColorSpace::HSV,
            // the number of bands is not part of the enum
            Self::ZilUnknownColorspace | Self::ZilMultiBand => ColorSpace::Unknown,
        }
    }
}
impl From<ColorSpace> for ZImageColorspace {
    fn from(value: ColorSpace) -> Self {
        // Remember to also do for to_colorspace
        match value {
            ColorSpace::RGB => ZImageColorspace::ZilRGB,
            ColorSpace::RGBA => ZImageColorspace::ZilRGBA,
            ColorSpace::YCbCr => ZImageColorspace::ZilYCbCr,
            ColorSpace::Luma => ZImageColorspace::ZilLuma,
            ColorSpace::LumaA => ZImageColorspace::ZilLumaA,
            ColorSpace::YCCK => ZImageColorspace::ZilYCCK,
            ColorSpace::CMYK => ZImageColorspace::ZilCMYK,
            ColorSpace::BGR => ZImageColorspace::ZilBGR,
            ColorSpace::BGRA => ZImageColorspace::ZilBGRA,
            ColorSpace::ARGB => ZImageColorspace::ZilARGB,
            ColorSpace::HSV => ZImageColorspace::ZilHSV,
            ColorSpace::HSL => ZImageColorspace::ZilHSL,
            ColorSpace::MultiBand(_) => ZImageColorspace::ZilMultiBand,
            _ => ZImageColorspace::ZilUnknownColorspace,
        }
    }
}

/// Whether images can be saved in a format
#[no_mangle]
pub extern "C" fn zil_format_has_encoder(format: ZImageFormat) -> bool {
    format.to_format().has_encoder()
}

/// Whether images in a format can be opened
#[no_mangle]
pub extern "C" fn zil_format_has_decoder(format: ZImageFormat) -> bool {
    format.to_format().has_decoder()
}

///\brief Creates a new depth that can be passed to functions that require
/// depth
///
/// \returns ImageDepth with a value of ImageDepth::Unknown
#[no_mangle]
extern "C" fn zil_imdepth_new() -> ZImageDepth {
    ZImageDepth::ZilUnknownDepth
}

/// Resampling filters for `zil_imgproc_resize`
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub enum ZResizeMethod {
    /// Lanczos with 3 lobes: sharp, the usual choice for photos
    ZilResizeLanczos3,
    /// Lanczos with 2 lobes: a little softer, with less ringing
    ZilResizeLanczos2,
    /// Bicubic
    ZilResizeBicubic,
    /// Catmull-Rom cubic
    ZilResizeCatmullRom,
    /// Mitchell-Netravali cubic: smooth, with little ringing
    ZilResizeMitchell,
    /// Cubic B-spline: the softest
    ZilResizeBSpline,
    /// Hermite cubic
    ZilResizeHermite,
    /// Sinc
    ZilResizeSinc,
    /// Bilinear
    ZilResizeBilinear,
    /// Average of the covered pixels when shrinking, repeated pixels when enlarging
    ZilResizeBox,
    /// A copy of the nearest pixel
    ZilResizeNearest,
}

impl ZResizeMethod {
    pub(crate) fn to_method(self) -> ResizeMethod {
        match self {
            Self::ZilResizeLanczos3 => ResizeMethod::Lanczos3,
            Self::ZilResizeLanczos2 => ResizeMethod::Lanczos2,
            Self::ZilResizeBicubic => ResizeMethod::Bicubic,
            Self::ZilResizeCatmullRom => ResizeMethod::CatmullRom,
            Self::ZilResizeMitchell => ResizeMethod::Mitchell,
            Self::ZilResizeBSpline => ResizeMethod::BSpline,
            Self::ZilResizeHermite => ResizeMethod::Hermite,
            Self::ZilResizeSinc => ResizeMethod::Sinc,
            Self::ZilResizeBilinear => ResizeMethod::Bilinear,
            Self::ZilResizeBox => ResizeMethod::Box,
            Self::ZilResizeNearest => ResizeMethod::Nearest,
        }
    }
}

/// How `zil_imgproc_resize_fit` fits the image into the width and height it is given
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub enum ZResizeFit {
    /// Exactly the width and height, ignoring the aspect ratio
    ZilFitExact,
    /// As large as fits inside the box, keeping the aspect ratio
    ZilFitWithin,
    /// As small as covers the whole box, keeping the aspect ratio
    ZilFitFill,
    /// Like `ZilFitWithin`, but only ever shrinks
    ZilFitShrink,
    /// Like `ZilFitWithin`, but only ever enlarges
    ZilFitEnlarge,
    /// The width and height are percentages of the current ones
    ZilFitPercentage,
    /// Exactly the width, the height follows the aspect ratio
    ZilFitWidth,
    /// Exactly the height, the width follows the aspect ratio
    ZilFitHeight,
    /// About `width` pixels in total, keeping the aspect ratio
    ZilFitArea,
}

impl ZResizeFit {
    pub(crate) fn to_dimensions(self, width: usize, height: usize) -> ResizeDimensions {
        match self {
            Self::ZilFitExact => ResizeDimensions::Exact(width, height),
            Self::ZilFitWithin => ResizeDimensions::FitWithin(width, height),
            Self::ZilFitFill => ResizeDimensions::Fill(width, height),
            Self::ZilFitShrink => ResizeDimensions::ShrinkToFit(width, height),
            Self::ZilFitEnlarge => ResizeDimensions::EnlargeToFit(width, height),
            Self::ZilFitPercentage => ResizeDimensions::Percentage(width, height),
            Self::ZilFitWidth => ResizeDimensions::WidthOnly(width),
            Self::ZilFitHeight => ResizeDimensions::HeightOnly(height),
            Self::ZilFitArea => ResizeDimensions::Area(width),
        }
    }
}

/// Directions for `zil_imgproc_flip`
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub enum ZFlipDirection {
    /// Left to right
    ZilFlipHorizontal,
    /// Top to bottom
    ZilFlipVertical,
    /// Both, which is a rotation by 180 degrees
    ZilFlipRotate180,
}

impl ZFlipDirection {
    pub(crate) fn to_flip(self) -> FlipDirection {
        match self {
            Self::ZilFlipHorizontal => FlipDirection::Horizontal,
            Self::ZilFlipVertical => FlipDirection::Vertical,
            Self::ZilFlipRotate180 => FlipDirection::Rotate180,
        }
    }
}

/// Which half `zil_imgproc_mirror` keeps and reflects onto the other half
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub enum ZMirrorMode {
    /// Keep the top half
    ZilMirrorNorth,
    /// Keep the bottom half
    ZilMirrorSouth,
    /// Keep the right half
    ZilMirrorEast,
    /// Keep the left half
    ZilMirrorWest,
}

impl ZMirrorMode {
    pub(crate) fn to_mirror(self) -> MirrorMode {
        match self {
            Self::ZilMirrorNorth => MirrorMode::North,
            Self::ZilMirrorSouth => MirrorMode::South,
            Self::ZilMirrorEast => MirrorMode::East,
            Self::ZilMirrorWest => MirrorMode::West,
        }
    }
}

/// What `zil_imgproc_pad` fills the border with
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub enum ZPadMethod {
    /// A color
    ZilPadConstant,
    /// The pixels at the edge of the image
    ZilPadReplicate,
}

impl ZPadMethod {
    pub(crate) fn to_pad(self) -> PadMethod {
        match self {
            Self::ZilPadConstant => PadMethod::Constant,
            Self::ZilPadReplicate => PadMethod::Replicate,
        }
    }
}

/// Methods for `zil_imgproc_threshold`
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub enum ZThresholdMethod {
    /// White above the threshold, black otherwise
    ZilThresholdBinary,
    /// Black above the threshold, white otherwise
    ZilThresholdBinaryInv,
    /// The threshold above it, unchanged otherwise
    ZilThresholdTrunc,
    /// Unchanged above the threshold, black otherwise
    ZilThresholdToZero,
}

impl ZThresholdMethod {
    pub(crate) fn to_threshold(self) -> ThresholdMethod {
        match self {
            Self::ZilThresholdBinary => ThresholdMethod::Binary,
            Self::ZilThresholdBinaryInv => ThresholdMethod::BinaryInv,
            Self::ZilThresholdTrunc => ThresholdMethod::ThreshTrunc,
            Self::ZilThresholdToZero => ThresholdMethod::ThreshToZero,
        }
    }
}

/// The statistic `zil_imgproc_spatial` computes over each neighbourhood
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub enum ZSpatialOperation {
    /// Michelson contrast, `(max - min) / (max + min)`
    ZilSpatialContrast,
    /// The largest value (dilation)
    ZilSpatialMaximum,
    /// `max - min`
    ZilSpatialGradient,
    /// The smallest value (erosion)
    ZilSpatialMinimum,
    /// The average
    ZilSpatialMean,
}

impl ZSpatialOperation {
    pub(crate) fn to_spatial(self) -> SpatialOperations {
        match self {
            Self::ZilSpatialContrast => SpatialOperations::Contrast,
            Self::ZilSpatialMaximum => SpatialOperations::Maximum,
            Self::ZilSpatialGradient => SpatialOperations::Gradient,
            Self::ZilSpatialMinimum => SpatialOperations::Minimum,
            Self::ZilSpatialMean => SpatialOperations::Mean,
        }
    }
}

/// How `zil_imgproc_composite` combines the source with the image. The Porter-Duff
/// operators (up to `ZilCompositeXor`, `Clear`, `SrcAtop`, `DstOver`, `DstAtop`) are mostly
/// useful with alpha.
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub enum ZCompositeMethod {
    /// The source over the image, blended by the source's alpha
    ZilCompositeOver,
    /// The source replaces the image
    ZilCompositeSrc,
    /// The image is unchanged
    ZilCompositeDst,
    /// The image, only where the source is
    ZilCompositeDstIn,
    /// The image, only where the source is not
    ZilCompositeDstOut,
    /// The source, only where the image is
    ZilCompositeSrcIn,
    /// The source, only where the image is not
    ZilCompositeSrcOut,
    /// Both, where they do not overlap
    ZilCompositeXor,
    /// Multiply, which darkens
    ZilCompositeMultiply,
    /// Inverse of multiply, which lightens
    ZilCompositeScreen,
    /// Clear the image where the source lies
    ZilCompositeClear,
    /// The source on top, only where the image is
    ZilCompositeSrcAtop,
    /// The image over the source
    ZilCompositeDstOver,
    /// The image on top, only where the source is
    ZilCompositeDstAtop,
    /// Add the two, clamping at white
    ZilCompositeAdd,
    /// Add as much of the source as the image has transparency for
    ZilCompositeSaturate,
    /// Multiply or screen, depending on the image
    ZilCompositeOverlay,
    /// The darker of the two
    ZilCompositeDarken,
    /// The lighter of the two
    ZilCompositeLighten,
    /// Brighten the image to reflect the source
    ZilCompositeColorDodge,
    /// Darken the image to reflect the source
    ZilCompositeColorBurn,
    /// Multiply or screen, depending on the source
    ZilCompositeHardLight,
    /// A softer hard light
    ZilCompositeSoftLight,
    /// The absolute difference
    ZilCompositeDifference,
    /// Like difference, with lower contrast
    ZilCompositeExclusion,
}

impl ZCompositeMethod {
    pub(crate) fn to_composite(self) -> CompositeMethod {
        match self {
            Self::ZilCompositeOver => CompositeMethod::Over,
            Self::ZilCompositeSrc => CompositeMethod::Src,
            Self::ZilCompositeDst => CompositeMethod::Dst,
            Self::ZilCompositeDstIn => CompositeMethod::DstIn,
            Self::ZilCompositeDstOut => CompositeMethod::DstOut,
            Self::ZilCompositeSrcIn => CompositeMethod::SrcIn,
            Self::ZilCompositeSrcOut => CompositeMethod::SrcOut,
            Self::ZilCompositeXor => CompositeMethod::Xor,
            Self::ZilCompositeMultiply => CompositeMethod::Multiply,
            Self::ZilCompositeScreen => CompositeMethod::Screen,
            Self::ZilCompositeClear => CompositeMethod::Clear,
            Self::ZilCompositeSrcAtop => CompositeMethod::SrcAtop,
            Self::ZilCompositeDstOver => CompositeMethod::DstOver,
            Self::ZilCompositeDstAtop => CompositeMethod::DstAtop,
            Self::ZilCompositeAdd => CompositeMethod::Add,
            Self::ZilCompositeSaturate => CompositeMethod::Saturate,
            Self::ZilCompositeOverlay => CompositeMethod::Overlay,
            Self::ZilCompositeDarken => CompositeMethod::Darken,
            Self::ZilCompositeLighten => CompositeMethod::Lighten,
            Self::ZilCompositeColorDodge => CompositeMethod::ColorDodge,
            Self::ZilCompositeColorBurn => CompositeMethod::ColorBurn,
            Self::ZilCompositeHardLight => CompositeMethod::HardLight,
            Self::ZilCompositeSoftLight => CompositeMethod::SoftLight,
            Self::ZilCompositeDifference => CompositeMethod::Difference,
            Self::ZilCompositeExclusion => CompositeMethod::Exclusion,
        }
    }
}

/// Where `zil_imgproc_composite_gravity` places the source
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub enum ZGravity {
    /// The center
    ZilGravityCenter,
    /// The top left corner
    ZilGravityTopLeft,
    /// The top right corner
    ZilGravityTopRight,
    /// The bottom left corner
    ZilGravityBottomLeft,
    /// The bottom right corner
    ZilGravityBottomRight,
}

impl ZGravity {
    pub(crate) fn to_gravity(self) -> Gravity {
        match self {
            Self::ZilGravityCenter => Gravity::Center,
            Self::ZilGravityTopLeft => Gravity::TopLeft,
            Self::ZilGravityTopRight => Gravity::TopRight,
            Self::ZilGravityBottomLeft => Gravity::BottomLeft,
            Self::ZilGravityBottomRight => Gravity::BottomRight,
        }
    }
}

/// Transfer functions for `zil_imgproc_transfer_curve`
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub enum ZTransferFunction {
    /// sRGB
    ZilTransferSrgb,
    /// Rec. 709
    ZilTransferRec709,
    /// A power of 2.2
    ZilTransferGamma2p2,
    /// A power of 2.8
    ZilTransferGamma2p8,
    /// SMPTE ST 428-1, digital cinema
    ZilTransferSmpte428,
    /// Logarithmic, range 100:1
    ZilTransferLog100,
    /// Logarithmic, range 100 * sqrt(10):1
    ZilTransferLog100Sqrt10,
    /// ITU-R BT.1361
    ZilTransferBt1361,
    /// SMPTE 240M
    ZilTransferSmpte240,
    /// IEC 61966-2-4
    ZilTransferIec61966,
    /// Linear
    ZilTransferLinear,
    /// Perceptual quantizer (SMPTE ST 2084), used by HDR10
    ZilTransferPQ,
    /// Hybrid log-gamma (ARIB STD-B67)
    ZilTransferHLG,
}

impl ZTransferFunction {
    pub(crate) fn to_transfer(self) -> TransferFunction {
        match self {
            Self::ZilTransferSrgb => TransferFunction::Srgb,
            Self::ZilTransferRec709 => TransferFunction::Rec709,
            Self::ZilTransferGamma2p2 => TransferFunction::Gamma2p2,
            Self::ZilTransferGamma2p8 => TransferFunction::Gamma2p8,
            Self::ZilTransferSmpte428 => TransferFunction::Smpte428,
            Self::ZilTransferLog100 => TransferFunction::Log100,
            Self::ZilTransferLog100Sqrt10 => TransferFunction::Log100Sqrt10,
            Self::ZilTransferBt1361 => TransferFunction::Bt1361,
            Self::ZilTransferSmpte240 => TransferFunction::Smpte240,
            Self::ZilTransferIec61966 => TransferFunction::Iec61966,
            Self::ZilTransferLinear => TransferFunction::Linear,
            Self::ZilTransferPQ => TransferFunction::PQ,
            Self::ZilTransferHLG => TransferFunction::HLG,
        }
    }
}

/// Which way `zil_imgproc_transfer_curve` converts
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub enum ZTransferDirection {
    /// From gamma-encoded samples to linear light
    ZilGammaToLinear,
    /// From linear light to gamma-encoded samples
    ZilLinearToGamma,
}

impl ZTransferDirection {
    pub(crate) fn to_conversion(self) -> ConversionType {
        match self {
            Self::ZilGammaToLinear => ConversionType::GammaToLinear,
            Self::ZilLinearToGamma => ConversionType::LinearToGamma,
        }
    }
}

/// Built-in color profiles for `zil_imgproc_color_transform`
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub enum ZColorProfile {
    /// sRGB
    ZilProfileSrgb,
    /// Adobe RGB (1998)
    ZilProfileAdobeRgb,
    /// Display P3
    ZilProfileDisplayP3,
    /// Display P3 with the PQ transfer function
    ZilProfileDisplayP3PQ,
    /// ITU-R BT.2020
    ZilProfileBt2020,
    /// DCI-P3 (digital cinema)
    ZilProfileDciP3,
    /// ACEScg, linear
    ZilProfileAcesCgLinear,
    /// CIE L*a*b*
    ZilProfileLab,
}

impl ZColorProfile {
    pub(crate) fn to_profile(self) -> ColorProfiles {
        match self {
            Self::ZilProfileSrgb => ColorProfiles::sRGB,
            Self::ZilProfileAdobeRgb => ColorProfiles::AdobeRgb,
            Self::ZilProfileDisplayP3 => ColorProfiles::DisplayP3,
            Self::ZilProfileDisplayP3PQ => ColorProfiles::DisplayP3PQ,
            Self::ZilProfileBt2020 => ColorProfiles::Bt2020,
            Self::ZilProfileDciP3 => ColorProfiles::DciP3,
            Self::ZilProfileAcesCgLinear => ColorProfiles::ACEScgLinear,
            Self::ZilProfileLab => ColorProfiles::LAB,
        }
    }
}

/// The axis `zil_imgproc_append` and `zil_imgproc_smush` join images along
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub enum ZJoinDirection {
    /// Side by side, left to right
    ZilJoinHorizontal,
    /// Top to bottom
    ZilJoinVertical,
}

impl ZJoinDirection {
    pub(crate) fn to_append(self) -> AppendDirection {
        match self {
            Self::ZilJoinHorizontal => AppendDirection::Horizontal,
            Self::ZilJoinVertical => AppendDirection::Vertical,
        }
    }
    pub(crate) fn to_smush(self) -> SmushDirection {
        match self {
            Self::ZilJoinHorizontal => SmushDirection::Horizontal,
            Self::ZilJoinVertical => SmushDirection::Vertical,
        }
    }
}

/// How hard the PNG encoder compresses
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub enum ZPngCompression {
    /// No compression
    ZilPngNone,
    /// DEFLATE level 1
    ZilPngFastest,
    /// DEFLATE level 3
    ZilPngFast,
    /// DEFLATE level 6, the default
    ZilPngBalanced,
    /// DEFLATE level 9: the smallest files, much slower
    ZilPngHigh,
}

impl ZPngCompression {
    pub(crate) fn to_compression(self) -> PngCompression {
        match self {
            Self::ZilPngNone => PngCompression::NoCompression,
            Self::ZilPngFastest => PngCompression::Fastest,
            Self::ZilPngFast => PngCompression::Fast,
            Self::ZilPngBalanced => PngCompression::Balanced,
            Self::ZilPngHigh => PngCompression::High,
        }
    }
}

/// Sizes a JPEG can be decoded at, which is faster than decoding it whole and resizing
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub enum ZJpegScale {
    /// The whole size, the default
    ZilJpegFull,
    /// 1/8 of the width and height
    ZilJpegEighth,
    /// 1/4 of the width and height
    ZilJpegQuarter,
    /// 3/8 of the width and height
    ZilJpegThreeEighths,
    /// 1/2 of the width and height
    ZilJpegHalf,
    /// 5/8 of the width and height
    ZilJpegFiveEighths,
    /// 3/4 of the width and height
    ZilJpegThreeQuarters,
    /// 7/8 of the width and height
    ZilJpegSevenEighths,
}

impl ZJpegScale {
    pub(crate) fn to_scale(self) -> Option<JpegScale> {
        match self {
            Self::ZilJpegFull => None,
            Self::ZilJpegEighth => Some(JpegScale::Eighth),
            Self::ZilJpegQuarter => Some(JpegScale::Quarter),
            Self::ZilJpegThreeEighths => Some(JpegScale::ThreeEighths),
            Self::ZilJpegHalf => Some(JpegScale::Half),
            Self::ZilJpegFiveEighths => Some(JpegScale::FiveEighths),
            Self::ZilJpegThreeQuarters => Some(JpegScale::ThreeQuarters),
            Self::ZilJpegSevenEighths => Some(JpegScale::SevenEighths),
        }
    }
}
