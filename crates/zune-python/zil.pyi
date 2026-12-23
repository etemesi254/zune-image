"""Python bindings for zune-image.

Every filter method returns a new `Image` by default, or modifies the image and
returns `None` when called with `in_place=True`.
"""
from os import PathLike
from typing import Any, ClassVar, Literal, Optional, Sequence, final, overload

import numpy as np
from numpy.typing import NDArray

__all__ = [
    "ImageFormat",
    "ColorSpace",
    "ImageDepth",
    "ImageThresholdType",
    "ResizeMethod",
    "ResizeFit",
    "FlipDirection",
    "MirrorMode",
    "CompositeMethod",
    "Gravity",
    "PadMethod",
    "SpatialOperation",
    "TransferFunction",
    "TransferDirection",
    "ColorProfile",
    "JoinDirection",
    "JpegScale",
    "PngCompression",
    "DecoderOptions",
    "EncoderOptions",
    "ImageInfo",
    "AffineTransform",
    "Image",
    "init_logger",
    "guess_format",
    "imread",
    "read_info",
    "average",
]

_Array = NDArray[np.uint8] | NDArray[np.uint16] | NDArray[np.float32]
_Path = str | PathLike[str]
# seconds, as a number or a (numerator, denominator) fraction
_Delay = float | tuple[int, int]
_Fill = float | tuple[float, float, float] | tuple[float, float, float, float]

@final
class ImageFormat:
    """Image file formats"""

    PNG: ClassVar[ImageFormat]
    JPEG: ClassVar[ImageFormat]
    BMP: ClassVar[ImageFormat]
    PPM: ClassVar[ImageFormat]
    PSD: ClassVar[ImageFormat]
    FarbFeld: ClassVar[ImageFormat]
    Qoi: ClassVar[ImageFormat]
    JPEG_XL: ClassVar[ImageFormat]
    HDR: ClassVar[ImageFormat]
    WEBP: ClassVar[ImageFormat]
    HEIC: ClassVar[ImageFormat]
    JPEG_2000: ClassVar[ImageFormat]
    GIF: ClassVar[ImageFormat]
    TIFF: ClassVar[ImageFormat]
    TGA: ClassVar[ImageFormat]
    Unknown: ClassVar[ImageFormat]
    def __int__(self) -> int: ...
    def has_encoder(self) -> bool:
        """Whether images can be saved in this format."""
    def has_decoder(self) -> bool:
        """Whether images in this format can be opened."""
    @staticmethod
    def from_extension(extension: str) -> Optional[ImageFormat]:
        """The format images with a file extension such as `"png"` are saved in."""

@final
class ColorSpace:
    """Colorspaces (channel layouts) of an image"""

    RGB: ClassVar[ColorSpace]
    RGBA: ClassVar[ColorSpace]
    Luma: ClassVar[ColorSpace]
    LumaA: ClassVar[ColorSpace]
    Unexposed: ClassVar[ColorSpace]
    YCbCr: ClassVar[ColorSpace]
    BGR: ClassVar[ColorSpace]
    BGRA: ClassVar[ColorSpace]
    CMYK: ClassVar[ColorSpace]
    Unknown: ClassVar[ColorSpace]
    HSL: ClassVar[ColorSpace]
    HSV: ClassVar[ColorSpace]
    ARGB: ClassVar[ColorSpace]
    YCCK: ClassVar[ColorSpace]
    MultiBand: ClassVar[ColorSpace]
    def __int__(self) -> int: ...

@final
class ImageDepth:
    """Bit depth of the image samples"""

    U8: ClassVar[ImageDepth]
    U16: ClassVar[ImageDepth]
    F32: ClassVar[ImageDepth]
    Unknown: ClassVar[ImageDepth]
    def __int__(self) -> int: ...

@final
class ImageThresholdType:
    """Thresholding methods for `Image.threshold`"""

    Binary: ClassVar[ImageThresholdType]
    BinaryInv: ClassVar[ImageThresholdType]
    ThreshTrunc: ClassVar[ImageThresholdType]
    ThreshToZero: ClassVar[ImageThresholdType]
    def __int__(self) -> int: ...

@final
class ResizeMethod:
    """Resampling filters for `Image.resize`"""

    Lanczos3: ClassVar[ResizeMethod]
    Lanczos2: ClassVar[ResizeMethod]
    Bilinear: ClassVar[ResizeMethod]
    Bicubic: ClassVar[ResizeMethod]
    CatmullRom: ClassVar[ResizeMethod]
    Mitchell: ClassVar[ResizeMethod]
    BSpline: ClassVar[ResizeMethod]
    Hermite: ClassVar[ResizeMethod]
    Sinc: ClassVar[ResizeMethod]
    Box: ClassVar[ResizeMethod]
    Nearest: ClassVar[ResizeMethod]
    def __int__(self) -> int: ...

@final
class ResizeFit:
    """How `Image.resize` fits the image into the width and height it is given"""

    Exact: ClassVar[ResizeFit]
    FitWithin: ClassVar[ResizeFit]
    Fill: ClassVar[ResizeFit]
    ShrinkToFit: ClassVar[ResizeFit]
    EnlargeToFit: ClassVar[ResizeFit]
    Percentage: ClassVar[ResizeFit]
    Area: ClassVar[ResizeFit]
    def __int__(self) -> int: ...

@final
class FlipDirection:
    """Directions for `Image.flip`"""

    Horizontal: ClassVar[FlipDirection]
    Vertical: ClassVar[FlipDirection]
    Rotate180: ClassVar[FlipDirection]
    def __int__(self) -> int: ...

@final
class MirrorMode:
    """Which half `Image.mirror` keeps and reflects onto the other half"""

    North: ClassVar[MirrorMode]
    South: ClassVar[MirrorMode]
    East: ClassVar[MirrorMode]
    West: ClassVar[MirrorMode]
    def __int__(self) -> int: ...

@final
class CompositeMethod:
    """How `Image.composite` combines the source with the image"""

    Over: ClassVar[CompositeMethod]
    Src: ClassVar[CompositeMethod]
    Dst: ClassVar[CompositeMethod]
    DstIn: ClassVar[CompositeMethod]
    DstOut: ClassVar[CompositeMethod]
    SrcIn: ClassVar[CompositeMethod]
    SrcOut: ClassVar[CompositeMethod]
    Xor: ClassVar[CompositeMethod]
    Multiply: ClassVar[CompositeMethod]
    Screen: ClassVar[CompositeMethod]
    Clear: ClassVar[CompositeMethod]
    SrcAtop: ClassVar[CompositeMethod]
    DstOver: ClassVar[CompositeMethod]
    DstAtop: ClassVar[CompositeMethod]
    Add: ClassVar[CompositeMethod]
    Saturate: ClassVar[CompositeMethod]
    Overlay: ClassVar[CompositeMethod]
    Darken: ClassVar[CompositeMethod]
    Lighten: ClassVar[CompositeMethod]
    ColorDodge: ClassVar[CompositeMethod]
    ColorBurn: ClassVar[CompositeMethod]
    HardLight: ClassVar[CompositeMethod]
    SoftLight: ClassVar[CompositeMethod]
    Difference: ClassVar[CompositeMethod]
    Exclusion: ClassVar[CompositeMethod]
    def __int__(self) -> int: ...

@final
class Gravity:
    """Where `Image.composite` places the source"""

    Center: ClassVar[Gravity]
    TopLeft: ClassVar[Gravity]
    TopRight: ClassVar[Gravity]
    BottomLeft: ClassVar[Gravity]
    BottomRight: ClassVar[Gravity]
    def __int__(self) -> int: ...

@final
class PadMethod:
    """What `Image.pad` fills the new border with"""

    Constant: ClassVar[PadMethod]
    Replicate: ClassVar[PadMethod]
    def __int__(self) -> int: ...

@final
class SpatialOperation:
    """The statistic `Image.spatial` computes over each neighbourhood"""

    Contrast: ClassVar[SpatialOperation]
    Maximum: ClassVar[SpatialOperation]
    Gradient: ClassVar[SpatialOperation]
    Minimum: ClassVar[SpatialOperation]
    Mean: ClassVar[SpatialOperation]
    def __int__(self) -> int: ...

@final
class TransferFunction:
    """Transfer functions for `Image.transfer_curve`"""

    Srgb: ClassVar[TransferFunction]
    Rec709: ClassVar[TransferFunction]
    Gamma2p2: ClassVar[TransferFunction]
    Gamma2p8: ClassVar[TransferFunction]
    Smpte428: ClassVar[TransferFunction]
    Log100: ClassVar[TransferFunction]
    Log100Sqrt10: ClassVar[TransferFunction]
    Bt1361: ClassVar[TransferFunction]
    Smpte240: ClassVar[TransferFunction]
    Iec61966: ClassVar[TransferFunction]
    Linear: ClassVar[TransferFunction]
    PQ: ClassVar[TransferFunction]
    HLG: ClassVar[TransferFunction]
    def __int__(self) -> int: ...

@final
class TransferDirection:
    """Which way `Image.transfer_curve` converts"""

    GammaToLinear: ClassVar[TransferDirection]
    LinearToGamma: ClassVar[TransferDirection]
    def __int__(self) -> int: ...

@final
class ColorProfile:
    """Built-in color profiles for `Image.color_transform`"""

    sRGB: ClassVar[ColorProfile]
    AdobeRgb: ClassVar[ColorProfile]
    DisplayP3: ClassVar[ColorProfile]
    Bt2020: ClassVar[ColorProfile]
    DciP3: ClassVar[ColorProfile]
    DisplayP3PQ: ClassVar[ColorProfile]
    ACEScgLinear: ClassVar[ColorProfile]
    LAB: ClassVar[ColorProfile]
    def __int__(self) -> int: ...

@final
class JoinDirection:
    """The axis `Image.append` and `Image.smush` join images along"""

    Horizontal: ClassVar[JoinDirection]
    Vertical: ClassVar[JoinDirection]
    def __int__(self) -> int: ...

@final
class JpegScale:
    """Sizes a JPEG can be decoded at, which is faster than decoding it whole and resizing"""

    Eighth: ClassVar[JpegScale]
    Quarter: ClassVar[JpegScale]
    ThreeEighths: ClassVar[JpegScale]
    Half: ClassVar[JpegScale]
    FiveEighths: ClassVar[JpegScale]
    ThreeQuarters: ClassVar[JpegScale]
    SevenEighths: ClassVar[JpegScale]
    def __int__(self) -> int: ...

@final
class PngCompression:
    """How hard the PNG encoder compresses"""

    NoCompression: ClassVar[PngCompression]
    Fastest: ClassVar[PngCompression]
    Fast: ClassVar[PngCompression]
    Balanced: ClassVar[PngCompression]
    High: ClassVar[PngCompression]
    def __int__(self) -> int: ...

@final
class DecoderOptions:
    """How images are decoded: limits, strictness and format specific settings.

    `strict` makes damaged files errors, `animated=False` decodes only the first frame.
    """

    def __new__(
        cls,
        *,
        max_width: Optional[int] = None,
        max_height: Optional[int] = None,
        strict: bool = False,
        animated: bool = True,
        inflate_limit: Optional[int] = None,
        png_strip_to_8bit: bool = False,
        png_add_alpha: bool = False,
        jpeg_colorspace: Optional[ColorSpace] = None,
        jpeg_scale: Optional[JpegScale] = None,
        jpeg_max_scans: Optional[int] = None,
    ) -> DecoderOptions: ...

@final
class EncoderOptions:
    """How images are encoded.

    `quality` (1-100) is for JPEG; `effort` is for GIF, TIFF and JPEG XL; `num_threads`
    for TIFF and JPEG XL; `intensity_target` (nits) for JPEG XL.
    """

    def __new__(
        cls,
        *,
        quality: int = 80,
        effort: int = 4,
        num_threads: int = 4,
        strip_metadata: bool = False,
        jpeg_progressive: bool = False,
        jpeg_optimize_huffman: bool = False,
        png_compression: PngCompression = ...,
        gif_dither: bool = False,
        intensity_target: Optional[float] = None,
    ) -> EncoderOptions: ...

@final
class ImageInfo:
    """What the headers of an image say, see `read_info`"""

    @property
    def width(self) -> int: ...
    @property
    def height(self) -> int: ...
    @property
    def depth(self) -> ImageDepth: ...
    @property
    def colorspace(self) -> ColorSpace:
        """The colorspace in the file; `Image.open` decodes JPEGs to RGB whatever it is."""
    @property
    def format(self) -> ImageFormat: ...
    @property
    def source_bits(self) -> Optional[int]:
        """Bits a sample has in the file, such as 10 or 12."""
    @property
    def orientation(self) -> Optional[int]:
        """The EXIF orientation, 1 to 8."""

@final
class AffineTransform:
    """Maps each point to `(a*x + b*y + tx, c*x + d*y + ty)`.

    Combine transforms with `@`; the right one is applied first.
    """

    def __new__(cls, a: float = 1.0, b: float = 0.0, c: float = 0.0, d: float = 1.0, tx: float = 0.0, ty: float = 0.0) -> AffineTransform: ...
    @staticmethod
    def rotation(angle: float) -> AffineTransform:
        """Rotate clockwise by an angle in degrees."""
    @staticmethod
    def scale(sx: float, sy: float) -> AffineTransform: ...
    @staticmethod
    def shear(shx: float, shy: float) -> AffineTransform: ...
    @staticmethod
    def translation(tx: float, ty: float) -> AffineTransform: ...
    def __matmul__(self, other: AffineTransform, /) -> AffineTransform: ...
    def inverse(self) -> Optional[AffineTransform]:
        """The transform that undoes this one, or `None` if there is none."""
    def transform_point(self, x: float, y: float) -> tuple[float, float]: ...
    def coefficients(self) -> tuple[float, float, float, float, float, float]:
        """`(a, b, c, d, tx, ty)`"""

@final
class Image:
    """An image: one or more frames of planar pixels, with metadata."""

    @staticmethod
    def open(file: _Path, options: Optional[DecoderOptions] = None) -> Image:
        """Decode an image file; the format is detected from its contents."""
    @staticmethod
    def from_bytes(bytes: bytes, options: Optional[DecoderOptions] = None) -> Image:
        """Decode an encoded image held in memory."""
    @staticmethod
    def from_numpy(array: _Array | NDArray[np.float64], colorspace: Optional[ColorSpace] = None) -> Image:
        """Create an image from a `(height, width)` or `(height, width, channels)` array.

        `colorspace` defaults to one matching the number of channels; more than 4 give
        a `ColorSpace.MultiBand` image. `float64` is converted to `float32`.
        """
    @staticmethod
    def fill(value: float, width: int, height: int, colorspace: ColorSpace = ..., depth: ImageDepth = ...) -> Image:
        """An image where every sample is `value`, in the depth's range (0-255 for U8).

        `colorspace` defaults to RGB and `depth` to U8.
        """
    def to_numpy(self) -> _Array:
        """Pixels as an array of shape `(height, width)` for grayscale or
        `(height, width, channels)` otherwise; `(frames, height, width, channels)`
        for animated images. The dtype follows the image depth."""
    def to_bytes(self, format: ImageFormat, options: Optional[EncoderOptions] = None) -> bytes:
        """Encode the image in `format`."""
    def save(self, file: _Path, format: Optional[ImageFormat] = None, options: Optional[EncoderOptions] = None) -> None:
        """Encode and write the image; without `format` it is chosen from the extension."""
    def dimensions(self) -> tuple[int, int]:
        """`(width, height)`"""
    def width(self) -> int: ...
    def height(self) -> int: ...
    def colorspace(self) -> ColorSpace: ...
    def depth(self) -> ImageDepth: ...
    def is_animated(self) -> bool:
        """Whether the image has more than one frame."""
    def frames_len(self) -> int:
        """The number of frames."""
    def set_channel_mask(self, channels: Optional[str] = None) -> None:
        """Limit later operations to some channels, like ImageMagick's `-channel`.

        `channels` is letters (`"R"`, `"GB"`, `"RGBA"`, `"CMYK"`), names (`"red"`,
        `"alpha"`, `"all"`, ...) or channel numbers (`"0,2"`); `None` selects all again.
        """
    def channel_mask(self) -> str:
        """The channels operations may change (`"all"` when no mask is set)."""
    def icc_profile(self) -> Optional[bytes]:
        """The embedded ICC profile, if any."""
    def set_icc_profile(self, icc: Optional[bytes]) -> None:
        """Embed an ICC profile (metadata only), or remove it with `None`."""
    def ssim(self, other: Image) -> float:
        """Mean structural similarity with `other`; 1.0 means identical."""
    def format(self) -> ImageFormat:
        """The format the image was decoded from, or `ImageFormat.Unknown`."""
    def channels(self) -> int:
        """The number of channels."""
    def source_bits(self) -> Optional[int]:
        """Bits a sample had in the file, such as 10 or 12, if known."""
    def is_premultiplied(self) -> bool:
        """Whether the color channels are multiplied by alpha."""
    def orientation(self) -> Optional[int]:
        """The EXIF orientation, 1 to 8; `auto_orient` applies it."""
    def exif(self) -> dict[str, str]:
        """The EXIF fields as text, e.g. `{"ExposureTime": "1/200 s"}`."""
    @staticmethod
    def from_frames(images: Sequence[Image], delays: _Delay | Sequence[_Delay] = ..., loop_count: int = 0) -> Image:
        """Create an animation. `delays` is as in `set_frame_delays`, a tenth of a second by
        default; a `loop_count` of 0 loops forever."""
    def frame(self, index: int) -> Image:
        """One frame of an animation as a still image."""
    def frames(self) -> list[Image]:
        """Every frame as a still image."""
    def frame_delays(self) -> list[tuple[int, int]]:
        """How long each frame is displayed, as `(numerator, denominator)` seconds."""
    def set_frame_delays(self, delays: _Delay | Sequence[_Delay]) -> None:
        """Set how long frames are displayed: one delay for all, or a list with one per frame."""
    def loop_count(self) -> Optional[int]:
        """How many times an animation plays, 0 for forever, `None` if the file didn't say."""
    def set_loop_count(self, loop_count: Optional[int]) -> None: ...

    @overload
    def affine_transform(self, a: float, b: float, c: float, d: float, tx: float = 0.0, ty: float = 0.0, in_place: Literal[False] = False) -> Image:
        """Map each point to `(a*x + b*y + tx, c*x + d*y + ty)`; the canvas grows to hold the result."""
    @overload
    def affine_transform(self, a: float, b: float, c: float, d: float, tx: float, ty: float, in_place: Literal[True]) -> None: ...
    @overload
    def affine_transform(self, a: float, b: float, c: float, d: float, tx: float = 0.0, ty: float = 0.0, *, in_place: Literal[True]) -> None: ...

    @overload
    def append(self, images: Image | Sequence[Image], direction: JoinDirection = ..., in_place: Literal[False] = False) -> Image:
        """Join this image and `images` side by side (or top to bottom)."""
    @overload
    def append(self, images: Image | Sequence[Image], direction: JoinDirection, in_place: Literal[True]) -> None: ...
    @overload
    def append(self, images: Image | Sequence[Image], direction: JoinDirection = ..., *, in_place: Literal[True]) -> None: ...

    @overload
    def auto_level(self, per_channel: bool = False, in_place: Literal[False] = False) -> Image:
        """Stretch the darkest value to black and the lightest to white; `per_channel` stretches each channel on its own."""
    @overload
    def auto_level(self, per_channel: bool, in_place: Literal[True]) -> None: ...
    @overload
    def auto_level(self, per_channel: bool = False, *, in_place: Literal[True]) -> None: ...

    @overload
    def auto_orient(self, in_place: Literal[False] = False) -> Image:
        """Rotate/flip according to the EXIF orientation; a no-op without EXIF data."""
    @overload
    def auto_orient(self, in_place: Literal[True]) -> None: ...

    @overload
    def bilateral(self, d: int, sigma_color: float, sigma_space: float, in_place: Literal[False] = False) -> Image:
        """Edge-preserving smoothing (8 and 16 bit images)."""
    @overload
    def bilateral(self, d: int, sigma_color: float, sigma_space: float, in_place: Literal[True]) -> None: ...

    @overload
    def bilateral_blur(self, width: int, height: Optional[int] = None, intensity_sigma: Optional[float] = None, spatial_sigma: Optional[float] = None, in_place: Literal[False] = False) -> Image:
        """Smooth flat areas and keep edges, by the brightness of whole pixels in a `width` x `height` window."""
    @overload
    def bilateral_blur(self, width: int, height: Optional[int] = None, intensity_sigma: Optional[float] = None, spatial_sigma: Optional[float] = None, *, in_place: Literal[True]) -> None: ...

    @overload
    def blend(self, image: Image, src_alpha: float, in_place: Literal[False] = False) -> Image:
        """`self = image * src_alpha + self * (1 - src_alpha)`. Both images must match in size, depth and colorspace."""
    @overload
    def blend(self, image: Image, src_alpha: float, in_place: Literal[True]) -> None: ...

    @overload
    def box_blur(self, radius: int, in_place: Literal[False] = False) -> Image:
        """Box blur."""
    @overload
    def box_blur(self, radius: int, in_place: Literal[True]) -> None: ...

    @overload
    def brighten(self, value: float, in_place: Literal[False] = False) -> Image:
        """Add `value` (-1.0 to 1.0, a fraction of the full range) to every sample."""
    @overload
    def brighten(self, value: float, in_place: Literal[True]) -> None: ...

    @overload
    def chop(self, width: int, height: int, x: int, y: int, in_place: Literal[False] = False) -> Image:
        """Remove `width` columns from `x` and `height` rows from `y`."""
    @overload
    def chop(self, width: int, height: int, x: int, y: int, in_place: Literal[True]) -> None: ...

    @overload
    def color_matrix(self, matrix: Sequence[Sequence[float]], in_place: Literal[False] = False) -> Image:
        """Transform the colors with a 4x5 matrix (rows r, g, b, a) on samples normalized to 0.0-1.0."""
    @overload
    def color_matrix(self, matrix: Sequence[Sequence[float]], in_place: Literal[True]) -> None: ...

    @overload
    def color_transform(self, profile: ColorProfile, in_place: Literal[False] = False) -> Image:
        """Convert into a built-in color profile and embed it. The source is the embedded profile, or sRGB."""
    @overload
    def color_transform(self, profile: ColorProfile, in_place: Literal[True]) -> None: ...

    @overload
    def composite(self, image: Image, method: CompositeMethod = ..., x: int = 0, y: int = 0, gravity: Optional[Gravity] = None, in_place: Literal[False] = False) -> Image:
        """Draw `image` on top of this one at `(x, y)`, or where `gravity` puts it. `image` is not copied."""
    @overload
    def composite(self, image: Image, method: CompositeMethod, x: int, y: int, gravity: Optional[Gravity], in_place: Literal[True]) -> None: ...
    @overload
    def composite(self, image: Image, method: CompositeMethod = ..., x: int = 0, y: int = 0, gravity: Optional[Gravity] = None, *, in_place: Literal[True]) -> None: ...

    @overload
    def contrast(self, contrast: float, in_place: Literal[False] = False) -> Image:
        """Change the contrast; -255.0 (flat grey) to 255.0, 0.0 leaves the image unchanged."""
    @overload
    def contrast(self, contrast: float, in_place: Literal[True]) -> None: ...

    @overload
    def convert_colorspace(self, to: ColorSpace, in_place: Literal[False] = False) -> Image:
        """Convert to another colorspace."""
    @overload
    def convert_colorspace(self, to: ColorSpace, in_place: Literal[True]) -> None: ...

    @overload
    def convert_depth(self, to: ImageDepth, in_place: Literal[False] = False) -> Image:
        """Convert to another bit depth."""
    @overload
    def convert_depth(self, to: ImageDepth, in_place: Literal[True]) -> None: ...

    @overload
    def convolve(self, weights: Sequence[float] | Sequence[Sequence[float]] | NDArray[Any], scale: float = 1.0, in_place: Literal[False] = False) -> Image:
        """Convolve with a 3x3, 5x5 or 7x7 kernel, given flat or as rows; results are multiplied by `scale`."""
    @overload
    def convolve(self, weights: Sequence[float] | Sequence[Sequence[float]] | NDArray[Any], scale: float, in_place: Literal[True]) -> None: ...
    @overload
    def convolve(self, weights: Sequence[float] | Sequence[Sequence[float]] | NDArray[Any], scale: float = 1.0, *, in_place: Literal[True]) -> None: ...

    @overload
    def crop(self, width: int, height: int, x: int, y: int, in_place: Literal[False] = False) -> Image:
        """Cut out `width x height` pixels starting at `(x, y)` from the top left."""
    @overload
    def crop(self, width: int, height: int, x: int, y: int, in_place: Literal[True]) -> None: ...

    @overload
    def despeckle(self, in_place: Literal[False] = False) -> Image:
        """Reduce speckle noise while keeping edges."""
    @overload
    def despeckle(self, in_place: Literal[True]) -> None: ...

    @overload
    def edge(self, radius: float = 1.0, in_place: Literal[False] = False) -> Image:
        """Find edges; flat areas become black."""
    @overload
    def edge(self, radius: float, in_place: Literal[True]) -> None: ...
    @overload
    def edge(self, radius: float = 1.0, *, in_place: Literal[True]) -> None: ...

    @overload
    def emboss(self, radius: float = 1.0, sigma: float = 1.0, in_place: Literal[False] = False) -> Image:
        """Make the image look raised."""
    @overload
    def emboss(self, radius: float, sigma: float, in_place: Literal[True]) -> None: ...
    @overload
    def emboss(self, radius: float = 1.0, sigma: float = 1.0, *, in_place: Literal[True]) -> None: ...

    @overload
    def equalize(self, per_channel: bool = False, in_place: Literal[False] = False) -> Image:
        """Histogram equalization, of the brightness or of each channel on its own."""
    @overload
    def equalize(self, per_channel: bool, in_place: Literal[True]) -> None: ...
    @overload
    def equalize(self, per_channel: bool = False, *, in_place: Literal[True]) -> None: ...

    @overload
    def exposure(self, exposure: float, black_point: float = 0.0, in_place: Literal[False] = False) -> Image:
        """`(sample - black_point) * exposure`; `exposure=1.0` leaves the image unchanged."""
    @overload
    def exposure(self, exposure: float, black_point: float, in_place: Literal[True]) -> None: ...
    @overload
    def exposure(self, exposure: float, black_point: float = 0.0, *, in_place: Literal[True]) -> None: ...

    @overload
    def flip(self, direction: FlipDirection, in_place: Literal[False] = False) -> Image:
        """Flip horizontally, vertically, or both (`FlipDirection.Rotate180`)."""
    @overload
    def flip(self, direction: FlipDirection, in_place: Literal[True]) -> None: ...

    @overload
    def fx(self, expression: str, in_place: Literal[False] = False) -> Image:
        """Apply a math expression to every sample, e.g. `"val * 0.5"` or `"r: r * 1.5"` (samples are 0.0-1.0)."""
    @overload
    def fx(self, expression: str, in_place: Literal[True]) -> None: ...

    @overload
    def gamma(self, gamma: float, in_place: Literal[False] = False) -> Image:
        """Gamma correction."""
    @overload
    def gamma(self, gamma: float, in_place: Literal[True]) -> None: ...

    @overload
    def gaussian_blur(self, sigma: float, in_place: Literal[False] = False) -> Image:
        """Gaussian blur; a sigma of 0 or less does nothing."""
    @overload
    def gaussian_blur(self, sigma: float, in_place: Literal[True]) -> None: ...

    @overload
    def hald_clut(self, clut: Image, in_place: Literal[False] = False) -> Image:
        """Recolor with a Hald color lookup table image."""
    @overload
    def hald_clut(self, clut: Image, in_place: Literal[True]) -> None: ...

    @overload
    def horizontal_flip(self, in_place: Literal[False] = False) -> Image:
        """Mirror left to right."""
    @overload
    def horizontal_flip(self, in_place: Literal[True]) -> None: ...

    @overload
    def hsl_adjust(self, hue: float, saturation: float, lightness: float, in_place: Literal[False] = False) -> Image:
        """Rotate hue (degrees) and scale saturation and lightness."""
    @overload
    def hsl_adjust(self, hue: float, saturation: float, lightness: float, in_place: Literal[True]) -> None: ...

    @overload
    def icc_transform(self, icc: bytes, in_place: Literal[False] = False) -> Image:
        """Convert into the ICC profile `icc` and embed it. The source is the embedded profile, or sRGB."""
    @overload
    def icc_transform(self, icc: bytes, in_place: Literal[True]) -> None: ...

    @overload
    def invert(self, in_place: Literal[False] = False) -> Image:
        """Invert the colour channels."""
    @overload
    def invert(self, in_place: Literal[True]) -> None: ...

    @overload
    def level(self, black: float, white: float, gamma: float = 1.0, inverse: bool = False, in_place: Literal[False] = False) -> Image:
        """Make `black` black and `white` white (fractions); `inverse` does the opposite."""
    @overload
    def level(self, black: float, white: float, gamma: float = 1.0, inverse: bool = False, *, in_place: Literal[True]) -> None: ...

    @overload
    def median_filter(self, radius: int, in_place: Literal[False] = False) -> Image:
        """Median filter (8 and 16 bit images)."""
    @overload
    def median_filter(self, radius: int, in_place: Literal[True]) -> None: ...

    @overload
    def mirror(self, mode: MirrorMode, in_place: Literal[False] = False) -> Image:
        """Reflect one half of the image onto the other; `mode` is the half kept."""
    @overload
    def mirror(self, mode: MirrorMode, in_place: Literal[True]) -> None: ...

    @overload
    def pad(self, left: int, top: int, right: Optional[int] = None, bottom: Optional[int] = None, method: PadMethod = ..., fill: _Fill = 0.0, in_place: Literal[False] = False) -> Image:
        """Add a border; `right` and `bottom` default to `left` and `top`. `fill` is a normalized value or (r, g, b[, a]) tuple."""
    @overload
    def pad(self, left: int, top: int, right: Optional[int], bottom: Optional[int], method: PadMethod, fill: _Fill, in_place: Literal[True]) -> None: ...
    @overload
    def pad(self, left: int, top: int, right: Optional[int] = None, bottom: Optional[int] = None, method: PadMethod = ..., fill: _Fill = 0.0, *, in_place: Literal[True]) -> None: ...

    @overload
    def premultiply_alpha(self, in_place: Literal[False] = False) -> Image:
        """Multiply the color channels by alpha; a no-op without alpha."""
    @overload
    def premultiply_alpha(self, in_place: Literal[True]) -> None: ...

    @overload
    def resize(self, new_width: Optional[int] = None, new_height: Optional[int] = None, method: ResizeMethod = ..., in_place: Literal[False] = False, *, fit: ResizeFit = ...) -> Image:
        """Resize, with `ResizeMethod.Lanczos3` by default. `fit` says how the image fits `new_width x new_height`; give only one side to keep the aspect ratio. With `ResizeFit.Area`, `new_width` is the number of pixels."""
    @overload
    def resize(self, new_width: Optional[int], new_height: Optional[int], method: ResizeMethod, in_place: Literal[True], *, fit: ResizeFit = ...) -> None: ...
    @overload
    def resize(self, new_width: Optional[int] = None, new_height: Optional[int] = None, method: ResizeMethod = ..., *, in_place: Literal[True], fit: ResizeFit = ...) -> None: ...

    @overload
    def roll(self, x: int, y: int, in_place: Literal[False] = False) -> Image:
        """Move the image `x` right and `y` down, wrapping around."""
    @overload
    def roll(self, x: int, y: int, in_place: Literal[True]) -> None: ...

    @overload
    def rotate(self, angle: float, background: Optional[_Fill] = None, in_place: Literal[False] = False) -> Image:
        """Rotate clockwise by `angle` degrees; the canvas grows. `background` fills the uncovered corners."""
    @overload
    def rotate(self, angle: float, background: Optional[_Fill], in_place: Literal[True]) -> None: ...
    @overload
    def rotate(self, angle: float, background: Optional[_Fill] = None, *, in_place: Literal[True]) -> None: ...

    @overload
    def scharr(self, in_place: Literal[False] = False) -> Image:
        """Scharr edge detection."""
    @overload
    def scharr(self, in_place: Literal[True]) -> None: ...

    @overload
    def sharpen(self, sigma: float, threshold: int = 0, percentage: int = 100, in_place: Literal[False] = False) -> Image:
        """Unsharp mask."""
    @overload
    def sharpen(self, sigma: float, threshold: int, percentage: int, in_place: Literal[True]) -> None: ...
    @overload
    def sharpen(self, sigma: float, threshold: int = 0, percentage: int = 100, *, in_place: Literal[True]) -> None: ...

    @overload
    def smush(self, images: Image | Sequence[Image], direction: JoinDirection = ..., offset: int = 0, in_place: Literal[False] = False) -> Image:
        """Like `append`, with `offset` pixels between images (negative values overlap them)."""
    @overload
    def smush(self, images: Image | Sequence[Image], direction: JoinDirection, offset: int, in_place: Literal[True]) -> None: ...
    @overload
    def smush(self, images: Image | Sequence[Image], direction: JoinDirection = ..., offset: int = 0, *, in_place: Literal[True]) -> None: ...

    @overload
    def sobel(self, in_place: Literal[False] = False) -> Image:
        """Sobel edge detection."""
    @overload
    def sobel(self, in_place: Literal[True]) -> None: ...

    @overload
    def spatial(self, radius: int, operation: SpatialOperation, in_place: Literal[False] = False) -> Image:
        """Replace each pixel with a statistic of its `(2 * radius + 1)` square neighbourhood."""
    @overload
    def spatial(self, radius: int, operation: SpatialOperation, in_place: Literal[True]) -> None: ...

    @overload
    def splice(self, width: int, height: int, x: int, y: int, fill: _Fill = 1.0, in_place: Literal[False] = False) -> Image:
        """Insert `width` columns at `x` and `height` rows at `y` of `fill`, white by default."""
    @overload
    def splice(self, width: int, height: int, x: int, y: int, fill: _Fill = 1.0, *, in_place: Literal[True]) -> None: ...

    @overload
    def stretch_contrast(self, lower: float, upper: float, in_place: Literal[False] = False) -> Image:
        """Map `lower..upper` to the full range. Values are in the image's own sample range (0-255, 0-65535 or 0.0-1.0)."""
    @overload
    def stretch_contrast(self, lower: float, upper: float, in_place: Literal[True]) -> None: ...

    @overload
    def threshold(self, value: float, method: ImageThresholdType = ..., in_place: Literal[False] = False) -> Image:
        """Threshold each channel against `value`."""
    @overload
    def threshold(self, value: float, method: ImageThresholdType, in_place: Literal[True]) -> None: ...
    @overload
    def threshold(self, value: float, method: ImageThresholdType = ..., *, in_place: Literal[True]) -> None: ...

    @overload
    def transfer_curve(self, function: TransferFunction, direction: TransferDirection, in_place: Literal[False] = False) -> Image:
        """Convert between gamma-encoded and linear-light samples."""
    @overload
    def transfer_curve(self, function: TransferFunction, direction: TransferDirection, in_place: Literal[True]) -> None: ...

    @overload
    def transform(self, transform: AffineTransform, in_place: Literal[False] = False) -> Image:
        """Transform with an `AffineTransform`; the canvas grows to hold the result."""
    @overload
    def transform(self, transform: AffineTransform, in_place: Literal[True]) -> None: ...

    @overload
    def transpose(self, in_place: Literal[False] = False) -> Image:
        """Swap rows and columns."""
    @overload
    def transpose(self, in_place: Literal[True]) -> None: ...

    @overload
    def trim(self, fuzz: float = 0.0, in_place: Literal[False] = False) -> Image:
        """Cut away a border matching the corner color; `fuzz` (0.0-1.0) is the tolerance."""
    @overload
    def trim(self, fuzz: float, in_place: Literal[True]) -> None: ...
    @overload
    def trim(self, fuzz: float = 0.0, *, in_place: Literal[True]) -> None: ...

    @overload
    def unpremultiply_alpha(self, in_place: Literal[False] = False) -> Image:
        """Divide the color channels by alpha; a no-op without alpha."""
    @overload
    def unpremultiply_alpha(self, in_place: Literal[True]) -> None: ...

    @overload
    def vertical_flip(self, in_place: Literal[False] = False) -> Image:
        """Mirror top to bottom."""
    @overload
    def vertical_flip(self, in_place: Literal[True]) -> None: ...


def imread(file: _Path) -> _Array:
    """Decode an image file straight to a numpy array (first frame, RGB order)."""

def guess_format(bytes: bytes) -> ImageFormat:
    """Guess the format of an encoded image from its first bytes."""

def read_info(source: _Path | bytes) -> ImageInfo:
    """Read the headers of an image file, or of its contents, without decoding its pixels."""

def average(images: Sequence[Image]) -> Image:
    """Average same-sized images pixel by pixel."""

def init_logger() -> None:
    """Forward zune's log messages to Python's `logging`."""
