use std::ffi::c_void;
use std::mem::size_of_val;
use std::num::NonZeroU32;
use std::ptr;

use libc::c_char;
use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::{DecoderOptions, EncoderOptions};
use zune_image::channel::{Channel, Pod};
use zune_image::codecs::ImageFormat;
use zune_image::errors::ImageErrors;

use crate::enums::{ZImageColorspace, ZImageDepth, ZImageFormat};
use crate::errno::ZStatusType::{ZilDecodeErrors, ZilImageIsNull, ZilIoErrors};
use crate::errno::{ZStatus, ZStatusType};
use crate::options::{decoder_options, encoder_options, ZDecoderOptions, ZEncoderOptions};
use crate::utils::{guard, image_ref, slice, string, to_malloc, Failure};
use crate::ZImage;

/// Get the image width from the image
#[no_mangle]
extern "C" fn zil_zimg_width(image: *mut ZImage, status: *mut ZStatus) -> usize {
    if image.is_null() {
        if !status.is_null() {
            unsafe { *status = ZStatus::new("Image null", ZilImageIsNull) };
        }
        return 0;
    }
    unsafe { (*image).dimensions().0 }
}

/// Get image height from image
#[no_mangle]
extern "C" fn zil_zimg_height(image: *mut ZImage, status: *mut ZStatus) -> usize {
    if image.is_null() {
        if !status.is_null() {
            unsafe { *status = ZStatus::new("Image null", ZilImageIsNull) };
        }
        return 0;
    }
    unsafe { (*image).dimensions().1 }
}

/// Get image depth from image
#[no_mangle]
extern "C" fn zil_zimg_depth(image: *mut ZImage, status: *mut ZStatus) -> ZImageDepth {
    if image.is_null() {
        if !status.is_null() {
            unsafe { *status = ZStatus::new("Image null", ZilImageIsNull) };
        }
        return ZImageDepth::ZilUnknownDepth;
    }
    unsafe { ZImageDepth::from((*image).depth()) }
}

/// Get image colorspace from image
#[no_mangle]
extern "C" fn zil_zimg_colorspace(image: *mut ZImage, status: *mut ZStatus) -> ZImageColorspace {
    if image.is_null() {
        if !status.is_null() {
            unsafe { *status = ZStatus::new("Image null", ZilImageIsNull) };
        }
        return ZImageColorspace::ZilUnknownColorspace;
    }
    unsafe { ZImageColorspace::from((*image).colorspace()) }
}

/// Get the number of channels an image has, 0 if it is null
#[no_mangle]
pub extern "C" fn zil_zimg_channels(image: *const ZImage) -> usize {
    unsafe { image.as_ref() }.map_or(0, |image| image.colorspace().num_components())
}

/// Get output size, this returns the minimum array needed to hold a single
/// interleaved frame of an image
///
/// \param image: A non-null image instance
/// \param status: A non-null status instance
///
/// \returns the number of bytes needed to store the image or 0 in case image is null
#[no_mangle]
pub extern "C" fn zil_zimg_get_out_buffer_size(
    image: *const ZImage, status: *mut ZStatus
) -> usize {
    guard(status, || Ok(frame_size(image_ref(image)?))).unwrap_or(0)
}

/// The size of one interleaved frame in bytes
pub(crate) fn frame_size(image: &ZImage) -> usize {
    let (w, h) = image.dimensions();
    w * h * image.colorspace().num_components() * image.depth().size_of()
}

/// Write image bytes to output array of output size
///
/// This writes interleaved raw pixels to buffer and returns bytes written
///
/// This is the preffered method to extract raw bytes from the image and can work with any
/// image type, provided you alias it here, i.e if you say for example want float hdr data
///
/// convert pointer to u8 and multiply output size by sizeof float
///
/// For animated images this is the first frame, see `zil_zimg_write_frame_to_output` for others
#[no_mangle]
pub extern "C" fn zil_zimg_write_to_output(
    image: *const ZImage, output: *mut u8, output_size: usize, status: *mut ZStatus
) -> usize {
    guard(status, || {
        let image = image_ref(image)?;
        if output.is_null() {
            return Err(Failure::new(ZStatusType::ZilNotEnoughSpaceInDest, "The output is null"));
        }
        write_frame(image, 0, unsafe { std::slice::from_raw_parts_mut(output, output_size) })
    })
    .unwrap_or(0)
}

/// Write the interleaved pixels of a frame, returning the bytes written
pub(crate) fn write_frame(
    image: &ZImage, frame: usize, output: &mut [u8]
) -> Result<usize, Failure> {
    let frame = image.frames_ref().get(frame).ok_or_else(|| {
        let message = format!("There is no frame {frame}, the image has {}", image.frames_len());
        Failure::new(ZStatusType::ZilGeneric, message)
    })?;
    let size = frame_size(image);
    let Some(output) = output.get_mut(..size) else {
        let message = format!("Expected buffer of size {size}, but found {}", output.len());
        return Err(Failure::new(ZStatusType::ZilNotEnoughSpaceInDest, message));
    };
    let channels = frame.channels_ref(image.colorspace(), false);

    fn write<T: Copy + Default + Pod>(
        channels: &[Channel], output: &mut [u8]
    ) -> Result<usize, Failure> {
        // safety: every bit pattern is valid for the integer and float types used
        let (a, samples, c) = unsafe { output.align_to_mut::<T>() };
        if !a.is_empty() || !c.is_empty() {
            return Err(ImageErrors::GenericStr("Unaligned output").into());
        }
        if let [channel] = channels {
            samples.copy_from_slice(channel.reinterpret_as().map_err(ImageErrors::from)?);
        } else {
            zune_image::utils::swizzle_channels(channels, samples).map_err(ImageErrors::from)?;
        }
        Ok(size_of_val(samples))
    }
    match image.depth() {
        BitDepth::Eight => write::<u8>(channels, output),
        BitDepth::Sixteen => write::<u16>(channels, output),
        BitDepth::Float32 => write::<f32>(channels, output),
        _ => Err(ImageErrors::GenericStr("Unknown depth").into())
    }
}

/// Create an empty dummy image struct
///
/// This can now be passed to functions that require a pointer to a ZImage
///
/// This is the preferred way to initialize this, not via memset or malloc+sizeof
#[no_mangle]
pub extern "C" fn zil_zimg_new() -> *mut ZImage {
    Box::into_raw(Box::new(ZImage::new(vec![], BitDepth::Unknown, 0, 0, ColorSpace::Unknown)))
}
/// Free an image
///
/// This drops the image and associated memory buffers
#[no_mangle]
pub extern "C" fn zil_zimg_free(image: *mut ZImage) {
    if !image.is_null() {
        drop(unsafe { Box::from_raw(image) });
    }
}
/// Open an image from disk into memory
///
/// This is the method recommended to use when you want to decode an image and apply operations
/// to it
///
/// \param file: A nul-terminated file containing an image
/// \param image: After decoding, this will point to the image
/// \param status: Status information
#[no_mangle]
pub extern "C" fn zil_zimg_open(file: *const c_char, image: *mut ZImage, status: *mut ZStatus) {
    zil_zimg_open_with_options(file, image, ptr::null(), status);
}

/// Open an image from disk into memory, with options for the decoder
///
/// \param file: A nul-terminated file containing an image
/// \param image: After decoding, this will point to the image. Unchanged on errors
/// \param options: Decoder options, null for the defaults
/// \param status: Status information
#[no_mangle]
pub extern "C" fn zil_zimg_open_with_options(
    file: *const c_char, image: *mut ZImage, options: *const ZDecoderOptions,
    status: *mut ZStatus
) {
    guard(status, || {
        if image.is_null() {
            return Err(Failure::new(ZilImageIsNull, "Image null"));
        }
        let decoded = ZImage::open_with_options(string(file, "The file")?, decoder_options(options))
            .map_err(|err| {
                let code =
                    if matches!(err, ImageErrors::IoError(_)) { ZilIoErrors } else { ZilDecodeErrors };
                Failure::new(code, err.to_string())
            })?;
        unsafe { *image = decoded };
        Ok(())
    });
}

/// Decode an image already in memory
///
///
/// \param input: Input memory containing encoded image bytes
/// \param input_size: The size of input
/// \param image: After decoding, this will point to the image
/// \param status: Status information
#[no_mangle]
pub extern "C" fn zil_zimg_read_from_memory(
    input: *const u8, input_size: usize, image: *mut ZImage, status: *mut ZStatus
) {
    read_from_memory(input, input_size, image, DecoderOptions::new_fast(), status);
}

/// Decode an image already in memory, with options for the decoder
///
/// \param input: Input memory containing encoded image bytes
/// \param input_size: The size of input
/// \param image: After decoding, this will point to the image. Unchanged on errors
/// \param options: Decoder options, null for the defaults
/// \param status: Status information
#[no_mangle]
pub extern "C" fn zil_zimg_read_from_memory_with_options(
    input: *const u8, input_size: usize, image: *mut ZImage, options: *const ZDecoderOptions,
    status: *mut ZStatus
) {
    read_from_memory(input, input_size, image, decoder_options(options), status);
}

fn read_from_memory(
    input: *const u8, input_size: usize, image: *mut ZImage, options: DecoderOptions,
    status: *mut ZStatus
) {
    guard(status, || {
        if image.is_null() {
            return Err(Failure::new(ZilImageIsNull, "Image null"));
        }
        let input = slice(input, input_size, "The input")?;
        let decoded = ZImage::read(ZCursor::new(input), options)
            .map_err(|err| Failure::new(ZilDecodeErrors, err.to_string()))?;
        unsafe { *image = decoded };
        Ok(())
    });
}

/// \brief Write an image to disk
///
/// Format is inferred from the file extension
///
/// \param output_file: Output file to write into
///
/// \param image: The image we will be writing
///
/// \param status: Image operation status, query this to know if the operation succeeded
#[no_mangle]
pub extern "C" fn zil_zimg_write_to_disk(
    output_file: *const c_char, image: *const ZImage, status: *mut ZStatus
) {
    write_to_disk(output_file, image, None, EncoderOptions::default(), status);
}

/// \brief Write an image to disk
///
/// Format is the one passed to the function
///
/// \param output_file: Output file to write into
///
/// \param image: The image we will be writing
///
/// \param format: The image format to use for encoding
///
/// \param status: Image operation status, query this to know if the operation succeeded
#[no_mangle]
pub extern "C" fn zil_zimg_write_to_disk_with_format(
    output_file: *const c_char, image: *const ZImage, format: ZImageFormat, status: *mut ZStatus
) {
    write_to_disk(output_file, image, Some(format), EncoderOptions::default(), status);
}

/// \brief Write an image to disk, with options for the encoder
///
/// \param output_file: Output file to write into
///
/// \param image: The image we will be writing
///
/// \param format: The image format to use for encoding, `ZilUnknownFormat` to use the file's
/// extension
///
/// \param options: Encoder options, null for the defaults
///
/// \param status: Image operation status, query this to know if the operation succeeded
#[no_mangle]
pub extern "C" fn zil_zimg_write_to_disk_with_options(
    output_file: *const c_char, image: *const ZImage, format: ZImageFormat,
    options: *const ZEncoderOptions, status: *mut ZStatus
) {
    let format = (format != ZImageFormat::ZilUnknownFormat).then_some(format);
    write_to_disk(output_file, image, format, encoder_options(options), status);
}

fn write_to_disk(
    file: *const c_char, image: *const ZImage, format: Option<ZImageFormat>,
    options: EncoderOptions, status: *mut ZStatus
) {
    guard(status, || {
        let image = image_ref(image)?;
        let file = string(file, "The file")?;
        match format {
            Some(format) => image.save_to_with_options(file, format.to_format(), options)?,
            None => image.save_with_options(file, options)?
        }
        Ok(())
    });
}

/// \brief Encode an image into memory
///
/// \param image: The image to encode
///
/// \param format: The image format to use for encoding
///
/// \param options: Encoder options, null for the defaults
///
/// \param output_size: The size of the encoded image is written here, CANNOT be null
///
/// \param status: Image operation status, query this to know if the operation succeeded
///
/// \returns The encoded image, free it with `zil_free`. Null on errors
#[no_mangle]
pub extern "C" fn zil_zimg_write_to_memory(
    image: *const ZImage, format: ZImageFormat, options: *const ZEncoderOptions,
    output_size: *mut usize, status: *mut ZStatus
) -> *mut u8 {
    guard(status, || {
        if output_size.is_null() {
            return Err(Failure::new(ZStatusType::ZilGeneric, "output_size is null"));
        }
        let format: ImageFormat = format.to_format();
        let bytes =
            image_ref(image)?.write_to_vec_with_options(format, encoder_options(options))?;
        let output = to_malloc(&bytes)?;
        unsafe { *output_size = bytes.len() };
        Ok(output)
    })
    .unwrap_or(ptr::null_mut())
}

/// Create a new copy of the image independent from the previous
/// one and return it
///
/// \param image: The image to clone
/// \returns: A fresh new copy of the image if everything goes well, otherwise null to indicate faliure
#[no_mangle]
extern "C" fn zil_zimg_clone(image: *const ZImage) -> *mut ZImage {
    if image.is_null() {
        return ptr::null_mut();
    }
    let image = unsafe { &*image };
    let new_img = zil_zimg_new();

    if new_img.is_null() {
        return ptr::null_mut();
    }
    unsafe { *new_img = image.clone() };
    new_img
}

/// Create an image from u8 pixels, the depth will be a bit depth of eight bits per sample
///
/// The pixels are expected to be interleaved, so if the image is in RGB, pixels should be in
/// R,G,B,R,G,B
///
/// \param pixels: Pointer to first sample, they are copied
/// \param length: Length of the pixel array in samples (not bytes), at least
/// `width * height * channels`
/// \param width: The image width
/// \param height: The image height
/// \param colorspace: The image colorspace
///
/// \returns The image, free it with `zil_zimg_free`. Null if the array is too short or the
/// colorspace is unknown
#[no_mangle]
pub extern "C" fn zil_zimg_from_u8(
    pixels: *const u8, length: usize, width: usize, height: usize, colorspace: ZImageColorspace
) -> *mut ZImage {
    from_pixels(pixels, length, width, height, colorspace.to_colorspace(), ZImage::from_u8)
}

/// Create an image from u16 pixels, the depth will be a bit depth of 16 bits per sample
///
/// The pixels are expected to be interleaved, so if the image is in RGB, pixels should be in
/// R,G,B,R,G,B
///
/// \param pixels: Pointer to first sample, they are copied
/// \param length: Length of the pixel array in samples (not bytes), at least
/// `width * height * channels`
/// \param width: The image width
/// \param height: The image height
/// \param colorspace: The image colorspace
///
/// \returns The image, free it with `zil_zimg_free`. Null if the array is too short or the
/// colorspace is unknown
#[no_mangle]
pub extern "C" fn zil_zimg_from_u16(
    pixels: *const u16, length: usize, width: usize, height: usize, colorspace: ZImageColorspace
) -> *mut ZImage {
    from_pixels(pixels, length, width, height, colorspace.to_colorspace(), ZImage::from_u16)
}

/// Create an image from f32 pixels, the depth will be a bit depth of 32 bits per sample
///
/// The pixels are expected to be interleaved, so if the image is in RGB, pixels should be in
/// R,G,B,R,G,B
///
/// \param pixels: Pointer to first sample, they are copied
/// \param length: Length of the pixel array in samples (not bytes), at least
/// `width * height * channels`
/// \param width: The image width
/// \param height: The image height
/// \param colorspace: The image colorspace
///
/// \returns The image, free it with `zil_zimg_free`. Null if the array is too short or the
/// colorspace is unknown
#[no_mangle]
pub extern "C" fn zil_zimg_from_f32(
    pixels: *const f32, length: usize, width: usize, height: usize, colorspace: ZImageColorspace
) -> *mut ZImage {
    from_pixels(pixels, length, width, height, colorspace.to_colorspace(), ZImage::from_f32)
}

/// Create an image with any number of channels, which have no meaning such as red or alpha
///
/// \param pixels: Pointer to the first sample, interleaved. `uint8_t`, `uint16_t` or `float`
/// samples depending on `depth`, they are copied
/// \param length: Length of the pixel array in samples (not bytes), at least
/// `width * height * bands`
/// \param width: The image width
/// \param height: The image height
/// \param bands: The number of channels
/// \param depth: The type of the samples
///
/// \returns The image, free it with `zil_zimg_free`. Null if the array is too short, or
/// the depth is unknown
#[no_mangle]
pub extern "C" fn zil_zimg_from_bands(
    pixels: *const c_void, length: usize, width: usize, height: usize, bands: u32,
    depth: ZImageDepth
) -> *mut ZImage {
    let Some(bands) = NonZeroU32::new(bands) else { return ptr::null_mut() };
    let color = ColorSpace::MultiBand(bands);
    match depth {
        ZImageDepth::ZilU8 => {
            from_pixels(pixels.cast(), length, width, height, color, ZImage::from_u8)
        }
        ZImageDepth::ZilU16 => {
            from_pixels(pixels.cast(), length, width, height, color, ZImage::from_u16)
        }
        ZImageDepth::ZilF32 => {
            from_pixels(pixels.cast(), length, width, height, color, ZImage::from_f32)
        }
        ZImageDepth::ZilUnknownDepth => ptr::null_mut()
    }
}

fn from_pixels<T>(
    pixels: *const T, length: usize, width: usize, height: usize, colorspace: ColorSpace,
    create: fn(&[T], usize, usize, ColorSpace) -> ZImage
) -> *mut ZImage {
    let size = width
        .checked_mul(height)
        .and_then(|size| size.checked_mul(colorspace.num_components()));
    match size {
        Some(size) if size != 0 && size <= length => guard(ptr::null_mut(), || {
            let pixels = slice(pixels, size, "The pixel array")?;
            Ok(Box::into_raw(Box::new(create(pixels, width, height, colorspace))))
        })
        .unwrap_or(ptr::null_mut()),
        _ => ptr::null_mut()
    }
}

/// Create an image of a single color, or rather a single value for every channel
///
/// \param value: The value, in the range of the depth: 0-255, 0-65535 or 0.0-1.0
/// \param width: The image width
/// \param height: The image height
/// \param colorspace: The image colorspace
/// \param depth: The image depth
///
/// \returns The image, free it with `zil_zimg_free`. Null if the colorspace or depth is unknown
#[no_mangle]
pub extern "C" fn zil_zimg_fill(
    value: f32, width: usize, height: usize, colorspace: ZImageColorspace, depth: ZImageDepth
) -> *mut ZImage {
    let colorspace = colorspace.to_colorspace();
    if colorspace.num_components() == 0 {
        return ptr::null_mut();
    }
    guard(ptr::null_mut(), || {
        // casts to integers clamp
        let image = match depth {
            ZImageDepth::ZilU8 => ZImage::fill(value as u8, colorspace, width, height),
            ZImageDepth::ZilU16 => ZImage::fill(value as u16, colorspace, width, height),
            ZImageDepth::ZilF32 => ZImage::fill(value, colorspace, width, height),
            ZImageDepth::ZilUnknownDepth => {
                return Err(Failure::new(ZStatusType::ZilGeneric, "Unknown depth"))
            }
        };
        Ok(Box::into_raw(Box::new(image)))
    })
    .unwrap_or(ptr::null_mut())
}
