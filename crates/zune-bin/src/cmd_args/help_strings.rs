pub const AFTER_HELP: &str =
    "ImageMagick compatible mode: zune magick input [options] output, see `zune magick -help`";

pub const BRIGHTEN_HELP: &str = "Brighten or darken an image.

The value is added to every sample as a fraction of the full range, so it works the
same for 8 bit, 16 bit and float images. Range is between -1.0 and 1.0:
-1.0 gives a black image, 1.0 gives a fully white image.

USAGE EXAMPLES:
  --brighten -0.1  (Darkens the image slightly)
  --brighten 0.4   (Significantly brightens the image)";

pub const TRANSPOSE_HELP: &str = "Transpose an image.

The transposition of an image is performed by swapping the 
X and Y indices of its array representation.
This mirrors the image along the image top-left to bottom-right diagonal.";

pub const COLORSPACE_HELP: &str = "Set alternative image colorspace.

E.g. this can be set to decode JPEG RGB images to RGBA colorspace 
by adding an extra alpha channel set to opaque.";

pub const THRESHOLD_HELP: &str = "Replace pixels in an image depending on intensity of the pixel.

FORMAT:
  <threshold> <mode>

MODES:
  binary         => max if src(x,y) > thresh, 0 otherwise
  binary_inv     => 0 if src(x,y) > thresh, max otherwise
  thresh_trunc   => thresh if src(x,y) > thresh, src(x,y) otherwise
  thresh_to_zero => src(x,y) if src(x,y) > thresh, 0 otherwise

USAGE EXAMPLES:
  --threshold 128 binary     (Standard black/white thresholding)
  --threshold 200 binary_inv (Inverted thresholding for bright spots)";

pub const CROP_HELP: &str = "Crop an image.

Cropping an image removes the outer unwanted layers from an image allowing focus on a subject.
Origin is defined from the top left of the image.

FORMAT:
  <width> <height> <x> <y>

PARAMETERS:
  * width:  How wide the new image should be
  * height: How tall the new image should be
  * x:      How many pixels horizontally from the origin cropping should start
  * y:      How many pixels vertically from the origin cropping should start

USAGE EXAMPLES:
  --crop 100 100 30 32 
  (Creates a 100x100 pixel image starting at coordinate X:30, Y:32 of the original)";

pub const BOX_BLUR_HELP: &str = "Apply a box blur to an image.

A box blur is simply an average of pixels across a length (defined by radius).
The greater the radius, the greater the blur effect. A radius of 1 doesn't do anything.
Speed is independent of radius.

USAGE EXAMPLES:
  --box-blur 5    (Standard box blur)
  --box-blur 50   (Heavy, wide blur)";

pub const GAUSSIAN_BLUR_HELP: &str = "Apply a gaussian blur to an image.

Sigma is a measure of how much to blur by. The higher the sigma the more pronounced the blur.
The implementation approximates a true 2D Gaussian kernel using very fast 1D box blurs.

USAGE EXAMPLES:
  --blur 1.5      (Subtle, natural-looking blur)
  --blur 5.0      (Strong blur)";

pub const RESIZE_HELP: &str = "Resize an image using ImageMagick-style geometry.

This command supports standard exact dimensions, percentages, and complex aspect-ratio bounding boxes using trailing modifier characters.

SUPPORTED FORMATS & MODIFIERS:
  * WxH       (Fit Within): Fits the image entirely inside the WxH box while preserving the original aspect ratio. (Default)
  * WxH^      (Fill):       Scales the image to completely cover the WxH box, preserving the aspect ratio.
  * WxH!      (Exact):      Forces the image to exactly WxH, ignoring the original aspect ratio (may distort).
  * WxH>      (Shrink):     Resizes the image to fit within WxH, but ONLY if the image is currently larger than the target.
  * WxH<      (Enlarge):    Resizes the image to fit within WxH, but ONLY if the image is currently smaller than the target.
  * W         (Width Only): E.g., '800'. Scales the width to 800 and automatically calculates the height to keep the aspect ratio.
  * xH        (Height Only): E.g., 'x600'. Scales the height to 600 and automatically calculates the width.
  * Area@     (Pixel Area): E.g., '400000@'. Scales the image so its total pixel count (W * H) equals the target area.
  * P%        (Uniform %):  E.g., '50%'. Scales both the width and height by the given percentage.
  * W%xH%     (Indep. %):   E.g., '50%x75%'. Scales the width and height by separate percentages.

NOTE ON SHELL USAGE:
If you use modifiers like '>', '<', or '^', you should wrap the argument in quotes to prevent your shell from interpreting them as redirects or pipes.

USAGE EXAMPLES:
  --resize 1920x1080         (Fits inside a 1080p box)
  --resize \"1920x1080^\"      (Covers a 1080p box)
  --resize \"1920x1080!\"      (Forces exactly 1920x1080)
  --resize \"800x600>\"        (Shrinks large images, leaves small ones alone)
  --resize 800               (Sets width to 800, scales height automatically)
  --resize x600              (Sets height to 600, scales width automatically)
  --resize 50%               (Shrinks image to half its size)

RESIZE METHOD:
Append :METHOD to pick the resampling filter, the default is bicubic.
Methods: lanczos, lanczos2, bilinear, bicubic, catmullrom, mitchell, bspline, hermite, sinc

  --resize 800x600:lanczos   (Fit inside 800x600 using Lanczos3)
  --resize 50%:bilinear --resize 200%:mitchell";

pub const BILATERAL_FILTER_HELP: &str =
    "Applies a bilateral filter to the image, which reduces noise while preserving edges.

FORMAT:
  <d>,<sigma_color>,<sigma_space>

PARAMETERS:
  * d (integer):
      Diameter of each pixel neighborhood used during filtering.
      If <= 0, it is automatically computed from sigma_space.
  * sigma_color (float):
      Filter sigma in the color space. A larger value mixes farther colors
      within the pixel neighborhood, resulting in larger areas of semi-equal color.
  * sigma_space (float):
      Filter sigma in the coordinate space. A larger value means farther pixels
      will influence each other as long as their colors are close enough.

USAGE EXAMPLES:
  --bilateral 9,75.0,75.0      (Standard smoothing)
  --bilateral -1,50.0,50.0     (Compute diameter automatically from space)";

pub const GRAYSCALE_HELP: &str = "Change image type from RGB to grayscale. This removes all color information and leaves only luminance.";

pub const FLIP_HELP: &str = "Flip an image on the vertical axis (top-to-bottom).";

pub const FLOP_HELP: &str = "Flop an image on the horizontal axis (left-to-right).";

pub const V_FLIP_HELP: &str = "Flip an image on the vertical axis (alias for flip).";

pub const MIRROR_HELP: &str = "Mirror the image in a specific direction.

VALID OPTIONS: 
  north, south, east, west

USAGE EXAMPLES:
  --mirror east";

pub const INVERT_HELP: &str = "Invert the colors of the image. For example, a black pixel becomes white, and a white pixel becomes black.";

pub const GAMMA_HELP: &str = "Perform a gamma correction on the image.

Values > 1.0 will lighten the midtones, while values < 1.0 will darken them.

USAGE EXAMPLES:
  --gamma 2.2     (Standard sRGB gamma correction)
  --gamma 0.8     (Darken midtones)";

pub const STRETCH_CONTRAST_HELP: &str = "Linearly stretch the contrast of an image.

Expects a lower and upper bound to stretch between,
effectively redistributing the pixel intensities to fill the available dynamic range.

USAGE EXAMPLES:
  --stretch-contrast 10.0 245.0";

pub const CONTRAST_HELP: &str = "Adjust the contrast of the image.

Positive values increase contrast (making brights brighter and darks darker),
while negative values decrease it (washing out the image).

USAGE EXAMPLES:
  --contrast 20.0   (Increase contrast)
  --contrast -15.0  (Decrease contrast)";

pub const DEPTH_HELP: &str = "Change the bit depth of the image (e.g., 8 or 16).

USAGE EXAMPLES:
  --depth 8       (Standard 8-bit per channel)
  --depth 16      (High-color 16-bit per channel)";

pub const AUTO_ORIENT_HELP: &str = "Automatically orient the image based on its EXIF Orientation tag.
This will automatically rotate or flip the image so it displays correctly based on how the camera was held.";

pub const EXPOSURE_HELP: &str = "Adjust the exposure of the image.

Each pixel is computed as (pixel - black) * exposure, so the exposure is a linear
multiplier: 1.0 leaves the image unchanged, 2.0 doubles the brightness (one stop)
and 0.5 halves it. Results are clamped to the valid range for 8 and 16 bit images.

An optional black level can follow after a comma. It is a value between 0.0 and 1.0,
scaled to the image depth, which is subtracted before the exposure is applied.

USAGE EXAMPLES:
  --exposure 2.0       (Brighten by one stop)
  --exposure 0.7       (Darken an overexposed image)
  --exposure 1.1,0.05  (Lift the black point and brighten slightly)";

pub const HUEROTATE_HELP: &str = "Apply a hue rotation to the image.

Accepts degrees between 0.0 and 360.0. This shifts all colors in the image around the color wheel.

USAGE EXAMPLES:
  --huerotate 90.0  (Shifts reds to greens, greens to blues, etc.)
  --huerotate 180.0 (Inverts the hues completely)";

pub const SATURATE_HELP: &str = "Adjust the color saturation of the image.

Positive values increase saturation (making colors more vibrant),
while negative values decrease it (pushing the image closer to grayscale).

USAGE EXAMPLES:
  --saturate 2.0    (Double the saturation)
  --saturate -0.5   (Reduce saturation by 50%)";

pub const LIGHTNESS_HELP: &str = "Adjust the overall lightness of the image.

Unlike exposure (which acts multiplicatively) or brighten (which adds raw pixel values),
lightness adjusts the L-channel in an HSL/LAB context. Accepts both positive and negative float values.

USAGE EXAMPLES:
  --lightness 10.0  (Lighten the image)
  --lightness -20.0 (Darken the image deeply)";

pub const ROTATE_HELP: &str = "Rotate the image clockwise by a specific angle in degrees.

NOTE ON AFFINE TRANSFORMATIONS:
For angles that are not exact right angles (e.g., 90, 180, 270),
the rotation is performed using an affine transformation.
This means the resulting image bounding box will grow to accommodate the tilted image,
 and the empty triangular areas at the corners will be filled with a background padding color.

USAGE EXAMPLES:
  --rotate 90     (Perfect right-angle rotation, keeps exact bounds)
  --rotate 45     (Affine rotation, introduces padding)
  --rotate -15    (Rotates counter-clockwise by 15 degrees)";

pub const QUALITY_HELP: &str =
    "Set the encoding quality for output formats that support it (e.g., JPEG, WebP).
Accepts an integer from 0 to 100, where 100 is maximum quality and lowest compression.

USAGE EXAMPLES:
  --quality 85";

pub const ENCODE_THREADS_HELP: &str =
    "Set the number of threads to use during image encoding to speed up the process.";

pub const EFFORT_HELP: &str =
    "Set the encoding effort/speed tradeoff for formats that support it.
Higher values result in smaller file sizes but take longer to encode.

PNG reads it like a zlib level: 0 stores the data uncompressed, 1-2 are the
fastest, 3 is fast, 4-6 balance speed and size (4 is the default) and 7 and
above compress hardest. JPEG XL, GIF and TIFF also use it.

USAGE EXAMPLES:
  --effort 9";

pub const PROGRESSIVE_HELP: &str = "Encode the image using progressive encoding.
This allows the image to load in successive waves of increasing quality over the web.";

pub const STRIP_HELP: &str =
    "Strip all metadata (EXIF, ICC profiles, etc.) from the image before saving.
Useful for reducing file size and removing sensitive information.";

pub const UNSHARPEN_HELP: &str = "Apply an unsharp mask to sharpen the image.

This algorithm works by comparing the image to a blurred version of itself.
If the brightness difference between the two exceeds the threshold,
the contrast at that edge is increased.

FORMAT:
  <sigma> <threshold> <percentage>

PARAMETERS:
  * sigma (float):
      The radius of the underlying Gaussian blur. Larger values affect wider edges.
  * threshold (integer):
      The minimum brightness difference (e.g., 0-255) needed before a pixel is sharpened.
  * percentage (integer):
      The strength multiplier for the sharpening effect.

USAGE EXAMPLES:
  --unsharpen 1.0 10 100    (Standard edge sharpening)
  --unsharpen 2.5 0 150     (Aggressive sharpening on wider edges)";

pub const STATISTIC_HELP: &str =
    "Replace each pixel with a specified statistic from its surrounding neighborhood.

FORMAT:
  <radius> <statistic>

VALID STATISTICS:
  median, mean, min, max, mode

USAGE EXAMPLES:
  --statistic 3 median   (Applies a 3px radius median filter, good for noise)
  --statistic 5 max      (Applies a 5px radius maximum filter, dilates bright areas)";

pub const MEAN_BLUR_HELP: &str = "Perform a mean blur on the image.
Requires a radius. Each pixel is replaced by the average of its neighbors.";

pub const SOBEL_HELP: &str = "Apply a 3x3 Sobel operator to find and highlight edges in the image.";

pub const SCHARR_HELP: &str = "Apply a 3x3 Scharr operator for edge detection.
Similar to Sobel but more sensitive to subtle gradients.";

pub const CONVOLVE_HELP: &str = "Apply a 3x3, 5x5 or 7x7 convolution kernel to the image.

The kernel can be given as:
  * A preset:  identity, sharpen, edge, emboss, box, gaussian3, gaussian5
  * A list of 9, 25 or 49 numbers separated by commas, spaces or semicolons,
    optionally followed by /DIVISOR to normalize the result
  * @FILE, a file containing the numbers (anything after # on a line is ignored),
    which is easier for 5x5 and 7x7 kernels
  * Separate numbers, for backwards compatibility: --convolve 0 -1 0 -1 5 -1 0 -1 0

If the first number is negative, attach the value with '=' so it is not read as a flag:
  --convolve=-1,-1,-1,-1,8,-1,-1,-1,-1

USAGE EXAMPLES:
  --convolve sharpen
  --convolve gaussian5
  --convolve \"1,2,1; 2,4,2; 1,2,1 / 16\"   (3x3 gaussian, normalized)
  --convolve @kernel7x7.txt";

pub const MEDIAN_BLUR_HELP: &str = "Perform a median blur on the image.

Replaces each pixel with the median value of its neighbors within the specified radius.
Excellent for removing salt-and-pepper noise without destroying sharp edges.

USAGE EXAMPLES:
  --median-blur 3";

pub const COLOR_TRANSFORM_HELP: &str =
    "Parse the ICC profile of the image and perform a color space transformation.

VALID OPTIONS: 
  rgb, adobe-rgb, display-p3, bt-2020

USAGE EXAMPLES:
  --color-transform display-p3";

pub const AFFINE_TRANSFORM_HELP: &str = "Apply a 2D affine transformation to the image.

An affine transformation is a linear mapping method that preserves points,
 straight lines, and planes. It requires 6 parameters representing a 3x3 matrix.

FORMAT:
  <a> <b> <c> <d> <tx> <ty>

MATRIX REPRESENTATION:
  | a  b  tx |
  | c  d  ty |
  | 0  0  1  |

* a & d control scaling.
* b & c control shearing/rotation.
* tx & ty control X and Y translation.

USAGE EXAMPLES:
  --affine-transform 1.0 0.0 0.0 1.0 50.0 100.0  
  (Translates the image 50px right and 100px down)
  
  --affine-transform 2.0 0.0 0.0 2.0 0.0 0.0     
  (Scales the image by 2x in both directions)";

pub const COMPOSITE_HELP: &str = r#"Composite the last two loaded images together.

This operation uses a stack-based architecture. It requires at least two 
input images (-i) to be loaded into the pipeline. 

STACK MECHANICS:
When --composite is called, it removes the last loaded image from the 
pipeline stack to use as the "Source" (overlay). It then composites this 
onto the previously loaded image, which acts as the "Destination" (background).

AVAILABLE METHODS (case insensitive):
  Over     - Standard alpha blending. Places the source over the destination.
  Src      - Replaces the destination completely with the source image.
  Dst      - Does nothing (leaves the destination image unchanged).
  SrcIn    - Shows the source only where the destination is opaque.
  SrcOut   - Shows the source only where the destination is transparent.
  DstIn    - Masks the background using the source's alpha channel.
  DstOut   - Cuts the source's shape out of the background.
  Xor      - Shows the source and destination where they do not overlap.
  Multiply - Multiplies colors, darkening the result.
  Screen   - Inverse multiply, lightening the result.
  Clear    - Clears the destination where the source lies.
  SrcAtop  - Shows the source only where the destination is opaque, keeping
             the destination's alpha.
  DstOver  - Places the destination over the source.
  DstAtop  - Shows the destination only where the source is opaque, over it.
  Add      - Adds the colors, clamping at white.
  Saturate - Adds as much of the source as the destination has room for.

  Blend modes, which respect both images' alpha:
  Overlay    - Multiply or Screen, depending on the destination.
  Darken     - The darker of the two colors.
  Lighten    - The lighter of the two colors.
  ColorDodge - Brightens the destination to reflect the source.
  ColorBurn  - Darkens the destination to reflect the source.
  HardLight  - Multiply or Screen, depending on the source.
  SoftLight  - A softer HardLight.
  Difference - The absolute difference of the two colors.
  Exclusion  - Like Difference, with lower contrast.

POSITION:
Append :POSITION to place the source, where POSITION is x,y or one of
center, top-left, top-right, bottom-left, bottom-right.
Without a position, the source is placed at the top-left corner (0,0).

EXAMPLES:
1. Basic overlay (defaults to top-left corner 0,0):
   zune -i background.png -i logo.png --composite Over -o final.png

2. Offset the overlay:
   zune -i bg.png -i logo.png --composite Over:150,50 -o final.png

3. Put a watermark in the bottom right corner:
   zune -i photo.png -i mark.png --composite Over:bottom-right -o final.png

Note: Both images must have the same bit depth and colorspace."#;

pub const BLEND_HELP: &str = "Blend the last two loaded images together.

This operation uses a stack-based architecture. It requires at least two 
input images (-i) to be loaded into the pipeline. 

STACK MECHANICS:
It removes the last loaded image from the stack (Source) and blends it onto 
the previously loaded image (Destination) based on the provided alpha.

ALPHA:
A float between 0.0 and 1.0. 
  - 0.0 keeps only the destination image.
  - 0.5 mixes them equally.
  - 1.0 keeps only the source image.

EXAMPLE:
  zune -i background.png -i overlay.png --blend 0.5 -o output.png";

pub const APPEND_HELP: &str = r#"Append (stitch) the last N loaded images together.

This removes the last n images from the stack, combines them into a
single larger image, and pushes the new image back onto the stack.

OPTIONS:
  horizontal - Stitches side-by-side (First image on Left, N on Right)
  vertical   - Stitches top-to-bottom (First image on Top, N on Bottom)

EXAMPLE:
  zune -i left.png -i right.png --append horizontal -o wide_output.png"#;

pub const SSIM_HELP: &str = r#"Calculate the Structural Similarity Index Measure (SSIM).

This compares the last two images loaded onto the stack and prints their
similarity score (MSSIM). A score of 1.0 means the images are perfectly identical.

STACK MECHANICS:
This operation is NON-DESTRUCTIVE. It peeks at the top two images but leaves them on the stack.

EXAMPLE:
  zune -i reference.png -i compressed.jpg --ssim
"#;

pub const HALD_CLUT: &str = r#"Apply a Hald-CLUT color grade to an image.

This operation uses a stack-based architecture. It requires exactly two 
input images (-i) to be loaded into the pipeline. 

STACK MECHANICS:
1. Load your target image (the photo you want to color grade).
2. Load your Hald-CLUT image (the 3D color lookup table, usually a 512x512 PNG).
3. Call --hald-clut. 

The CLUT image is popped from the stack, its color mappings are applied to 
the target image, and the target image remains on the stack for saving.

EXAMPLE:
  zune -i raw_photo.jpg -i cinematic_clut.png --hald-clut -o graded_photo.jpg"#;

pub const AVERAGE_HELP: &str = r#"Average all currently loaded images into a single image.

This operation consumes the ENTIRE stack. It calculates the mean value 
for every pixel across all loaded images to generate a single output image. 
This is highly effective for reducing high ISO noise in low-light photography.

STACK MECHANICS:
Pops all N images from the stack. Pushes 1 averaged image back.

EXAMPLE (Averaging 3 noisy photos):
  zune -i photo1.jpg -i photo2.jpg -i photo3.jpg --average -o clean_photo.jpg"#;


pub const FX_HELP:&str = r#"Apply a mathematical expression to the image using a fast JIT evaluator.

All pixel values are normalized to a 0.0 - 1.0 range during evaluation and 
clamped automatically before saving. 

SPATIAL VARIABLES:
  w, h         : Image width and height in pixels
  i, j         : Current X and Y pixel coordinates

CONSTANTS & BOUNDARIES (Must be uppercase!):
  MAX          : Maximum normalized value (e.g., 255.0 for U8, 65535.0 for U16, 1.0 for F32)
  MIN          : Minimum normalized value (0.0)
  PI, E        : Standard mathematical constants

COLORSPACE VARIABLES (Dynamically mapped based on active Colorspace):
  r, g, b, a   : RGB, RGBA, BGR, BGRA, ARGB 
  h, s, l      : HSL
  h, s, v      : HSV
  c, m, y, k   : CMYK
  y, cb, cr    : YCbCr, YCCK
  luma (or y)  : Luma / Grayscale

GENERIC CHANNELS:
  c0, c1... cN : Target an exact channel index (Required for MultiBand images)

CHANNEL TARGETING:
    By default, the result of the expression is applied to all color channels.
    To modify ONLY a specific channel, prefix your expression with the channel name and a colon.

PER CHANNEL APPLICATION
    To apply operations per channel, e.g increase exposure by 1.3 you can use the special operator `val`
    e.g --fx '1.3*val` will multiply r by 1.3,g by 1.3 and b by 1.3 and write them back into the channel.


EXAMPLES:
  Invert an image:
    zune -i photo.jpg --fx "1.0 -val" -o inverted.jpg

  Increase brightness by exactly 10 units (Safely handles 8-bit or 16-bit):
    zune -i photo.jpg --fx "val + (10 / MAX)" -o brighter.jpg

  Boost Saturation by 50% using HSL colorspace:
    zune -i photo.jpg --colorspace HSL --fx "s: s * 1.5" --colorspace RGB -o vivid.jpg

  Vignette effect (Darken corners based on distance from center):
    zune -i photo.jpg --fx "val * (1.0 - sqrt((i - w/2)^2 + (j - h/2)^2) / w)" -o vignette.jpg
  Boost only the Red channel by 30%:
    zune -i photo.jpg --fx "r: r * 1.3" -o boosted_reds.jpg

  Increase Saturation by 50% without affecting Hue or Lightness:
    zune -i photo.jpg --colorspace HSL --fx "s: s * 1.5" --colorspace RGB -o saturated.jpg
"#;
pub const SMUSH_HELP: &str = r#"Joins all images in the current stack into a single image.
A positive offset creates a gap between images, while a negative offset creates an overlap.

Append :h (horizontal, the default) or :v (vertical) to choose the direction.

Examples:
  --smush -20     (Overlaps images by 20 pixels, side by side)
  --smush 10:v    (Stacks images vertically with a 10 pixel gap)"#;

pub const PAD_HELP: &str = "Add a border around the image.

FORMAT:
  SIZE[:METHOD]

SIZE is one of:
  N         Pad every side by N pixels
  XxY       Pad left and right by X, and top and bottom by Y
  L,T,R,B   Pad left, top, right and bottom separately

METHOD is one of:
  constant  Fill the border with black (or transparent if the image has alpha). (Default)
  replicate Repeat the pixels at the edge of the image outwards
  VALUE     A number between 0.0 and 1.0, fill the border with that value
            (1.0 is white, applied to every channel including alpha)

USAGE EXAMPLES:
  --pad 10              (10 pixel black border)
  --pad 20x10:1.0       (White border, 20 pixels left/right and 10 top/bottom)
  --pad 0,0,0,50        (50 pixels added at the bottom only)
  --pad 8:replicate     (Extend the edges outwards by 8 pixels)";

pub const COLOR_MATRIX_HELP: &str = "Apply a color matrix to the image.

Each output channel is a weighted sum of the input R, G, B and A channels, plus an offset.

The matrix can be given as:
  * A preset, some with an optional or required value:
      identity
      invert
      grayscale[:AMOUNT]   AMOUNT 0.0 to 1.0, default 1.0
      sepia[:AMOUNT]       AMOUNT 0.0 to 1.0, default 1.0
      saturate:VALUE       0.0 is gray, 1.0 unchanged, above 1.0 more saturated
      hue-rotate:DEGREES
  * A list of numbers separated by commas, spaces or semicolons (semicolons can
    separate rows for readability). The number of values decides the layout:
      9   3x3 RGB matrix, alpha unchanged
      12  3x4 RGB matrix, the 4th column is an offset (0.0 to 1.0), alpha unchanged
      16  4x4 RGBA matrix
      20  4x5 RGBA matrix, the 5th column is an offset
  * @FILE, a file containing the numbers (anything after # on a line is ignored)

USAGE EXAMPLES:
  --color-matrix sepia
  --color-matrix sepia:0.4
  --color-matrix hue-rotate:120
  --color-matrix \"0,0,1; 0,1,0; 1,0,0\"            (swap red and blue)
  --color-matrix \"-1,0,0,1; 0,-1,0,1; 0,0,-1,1\"   (invert using offsets)
  --color-matrix @warm.txt";

pub const PREMULTIPLY_HELP: &str = "Multiply the color channels by the alpha channel.

This is a no-op for images without an alpha channel.";

pub const UNPREMULTIPLY_HELP: &str =
    "Divide the color channels by the alpha channel, undoing --premultiply.

This is lossy for 8 and 16 bit images, since precision was lost when premultiplying.
It is a no-op for images without an alpha channel.";

pub const LINEARIZE_HELP: &str = "Convert gamma encoded pixels to linear light.

Operations like blurring and resizing are more accurate in linear light. If the image is
already linear, this does nothing.

The transfer function defaults to srgb. Available functions:
  srgb, rec709, gamma2.2, gamma2.8, smpte428, log100, log100-sqrt10, bt1361,
  smpte240, iec61966, linear, pq, hlg

USAGE EXAMPLES:
  --linearize --resize 50% --delinearize
  --linearize pq";

pub const DELINEARIZE_HELP: &str = "Convert linear light pixels back to gamma encoding.

If the image is already gamma encoded, this does nothing.
Takes the same transfer functions as --linearize, defaulting to srgb.";

pub const HSV_ADJUST_HELP: &str = "Adjust hue, saturation and lightness in one step.

FORMAT:
  HUE,SATURATION,LIGHTNESS

HUE is in degrees (0 to 360), SATURATION and LIGHTNESS are multipliers where 1.0
leaves the image unchanged. This is the same as combining --huerotate, --saturate and
--lightness, but done in one pass.

USAGE EXAMPLES:
  --hsv-adjust 0,1.3,1.0     (More saturated)
  --hsv-adjust 30,0.8,1.1    (Shift hue, desaturate and brighten slightly)";

pub const LEVEL_HELP: &str = "Make BLACK black and WHITE white, and stretch the values between them
over the whole range, with an optional gamma correction.

FORMAT:
  BLACK,WHITE[,GAMMA]

BLACK and WHITE are fractions of the largest value (0.1 is 10%). A GAMMA above 1.0
lightens the middle values. Same as ImageMagick's -level.

USAGE EXAMPLES:
  --level 0.1,0.9         (more contrast)
  --level 0,1,1.5         (lighten the midtones)";

pub const INVERSE_LEVEL_HELP: &str = "The opposite of --level: black becomes BLACK and white becomes WHITE,
which lowers the contrast. Same as ImageMagick's +level.

FORMAT:
  BLACK,WHITE[,GAMMA]

USAGE EXAMPLES:
  --inverse-level 0.2,0.8   (a washed out look)";

pub const AUTO_LEVEL_HELP: &str = "Stretch the darkest value to black and the lightest to white.

By default every channel is stretched by the same amount, so colors don't change.
With per-channel each channel is stretched on its own, which also removes a color cast.
Same as ImageMagick's -auto-level.

USAGE EXAMPLES:
  --auto-level
  --auto-level per-channel";

pub const EQUALIZE_HELP: &str = "Histogram equalization: spread the values so each part of the range is
used by about as many pixels.

By default the histogram is of the brightness, which keeps colors close to what they
were. With per-channel each channel gets its own histogram. Same as ImageMagick's
-equalize.

USAGE EXAMPLES:
  --equalize
  --equalize per-channel";

pub const EDGE_HELP: &str = "Find edges: every pixel becomes how much it differs from the pixels
around it, so flat areas become black.

The window is 2 * ceil(RADIUS) + 1 pixels wide; 0 picks 5. Same as ImageMagick's -edge.

USAGE EXAMPLES:
  --edge 1";

pub const EMBOSS_HELP: &str = "Make the image look raised, as if pressed into metal.

FORMAT:
  RADIUS[,SIGMA]

SIGMA (default 1.0) is the standard deviation of the gaussian in pixels; a RADIUS of 0
picks a kernel size for it. Same as ImageMagick's -emboss.

USAGE EXAMPLES:
  --emboss 1
  --emboss 2,1.5";

pub const DESPECKLE_HELP: &str = "Reduce speckle noise while keeping edges, with Crimmins' hull
algorithm. Same as ImageMagick's -despeckle.";

pub const BILATERAL_BLUR_HELP: &str = "Smooth flat areas and keep edges, comparing the brightness of whole
pixels in a WIDTH x HEIGHT window.

FORMAT:
  WIDTH[,HEIGHT[,INTENSITY_SIGMA,SPATIAL_SIGMA]]

HEIGHT defaults to WIDTH. INTENSITY_SIGMA is how different the brightness may be, in
8 bit levels, the window's diagonal by default; SPATIAL_SIGMA is how far pixels count,
a quarter of the diagonal by default. Large windows are fast, they are approximated.
Same as ImageMagick's -bilateral-blur; --bilateral is OpenCV's filter.

USAGE EXAMPLES:
  --bilateral-blur 7
  --bilateral-blur 15,15,30,4";

pub const ROLL_HELP: &str = "Move the image X pixels right and Y down, wrapping around: what moves
out on one side comes back on the other. Negative values move left and up. Same as
ImageMagick's -roll.

USAGE EXAMPLES:
  --roll 100 -50";

pub const SPLICE_HELP: &str = "Insert WIDTH columns at X and HEIGHT rows at Y, of one color.

FORMAT:
  WIDTH,HEIGHT,X,Y[:COLOR]

COLOR is a name, #rrggbb, rgb(...) or none; white by default. Same as ImageMagick's
-splice, without the gravity.

USAGE EXAMPLES:
  --splice 0,20,0,0          (a white band 20 pixels high on top)
  --splice 10,0,50,0:red     (10 red columns from x = 50)";

pub const CHOP_HELP: &str = "Remove WIDTH columns starting at X and HEIGHT rows starting at Y.
Same as ImageMagick's -chop, without the gravity.

USAGE EXAMPLES:
  --chop 0 20 0 0           (remove the top 20 rows)";

pub const TRIM_HELP: &str = "Cut away a border whose color matches the image's corners.

FUZZ is how different a color can be from the corner's and still be cut, from 0.0
(exact, the default) to 1.0. Same as ImageMagick's -trim with -fuzz.

USAGE EXAMPLES:
  --trim
  --trim 0.05";

pub const DRAW_HELP: &str = "Draw shapes, paths and text with ImageMagick's drawing language (MVG).

The argument is the drawing, or @file to read it from a file. Each primitive starts
with the settings of the ones before it, as in ImageMagick's -draw; images can't be
loaded with the image primitive.

USAGE EXAMPLES:
  --draw \"fill red circle 50,50 50,10\"
  --draw \"stroke blue stroke-width 3 line 0,0 100,100\"
  --draw \"font-size 24 fill black text 10,30 'Hello'\"
  --draw @drawing.mvg";

pub const ICC_TRANSFORM_HELP: &str = "Convert from the image's ICC profile (sRGB if it has none) to the
profile in FILE, and embed it. Same as ImageMagick's -profile with an ICC file.

USAGE EXAMPLES:
  --icc-transform DisplayP3.icc";
