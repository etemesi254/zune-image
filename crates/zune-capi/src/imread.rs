use std::ffi::{c_char, CStr};
use std::ptr;

use zune_core::bit_depth::{BitDepth, ByteEndian};
use zune_core::bytestream::{ZByteReaderTrait, ZCursor, ZReader};
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_core::result::DecodingResult;
use zune_image::codecs::bmp::BmpDecoder;
use zune_image::codecs::farbfeld::FarbFeldDecoder;
use zune_image::codecs::gif::GifDecoder;
use zune_image::codecs::hdr::HdrDecoder;
use zune_image::codecs::jpeg::JpegDecoder;
use zune_image::codecs::png::PngDecoder;
use zune_image::codecs::ppm::PPMDecoder;
use zune_image::codecs::psd::PSDDecoder;
use zune_image::codecs::qoi::QoiDecoder;
use zune_image::codecs::tga::TgaDecoder;
use zune_image::codecs::tiff::TiffDecoder;
use zune_image::codecs::ImageFormat;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_image::traits::DecodeInto;

use crate::enums::{ZImageColorspace, ZImageDepth, ZImageFormat};
use crate::errno::{ZStatus, ZStatusType};
use crate::image::write_frame;
use crate::structs::ZImageMetadata;
use crate::utils::{guard, zil_free, Failure};

const OK: i64 = 1;
const ERROR: i64 = -1;
const STATUS_IS_NULL: i64 = -2;
/// Read image contents of a file and return a pointer to the decoded bytes
///
///
/// The allocator used is `libc::malloc`
///
/// @param file: The file to decode
///
/// @param width: Image width, after successful decoding the value stored will be the image width,
/// can be null
///
/// @param height: Image height, after successful decoding, the value stored will be the image height,can be null
///
/// @param depth: Image depth, after successful decoding, the value stored will be the image depth,can be null
///
/// @param channels: Number of channels in the image, after successful decoding, the value stored will be the
/// image channels, can be null
///
/// @param status: Image decoding status, query this before inspecting contents of buf, CANNOT be null
///
/// \returns A pointer to the first element of the image pixels, the length of this array is strictly
/// `width * height * channels * depth`. Free it with `zil_free`
///
/// In case the decoder cannot decode, returns `null` and the reason
/// why it can't be decoded is given in `status` parameter
///
#[no_mangle]
pub extern "C" fn zil_imread(
    file: *const c_char, width: *mut usize, height: *mut usize, depth: *mut ZImageDepth,
    channels: *mut usize, status: *mut ZStatus,
) -> *const c_char {
    if status.is_null() {
        return ptr::null();
    }
    if file.is_null() {
        unsafe { *status = ZStatus::new("In file is null", ZStatusType::ZilIoErrors) };
        return ptr::null();
    }
    // safety: The caller is supposed to uphold this
    let binding = unsafe { CStr::from_ptr(file) }.to_string_lossy();

    match std::fs::read(binding.as_ref()) {
        Ok(data) => zil_imdecode(data.as_ptr(), data.len(), width, height, depth, channels, status),
        Err(e) => {
            unsafe { *status = ZStatus::new(e.to_string(), ZStatusType::ZilIoErrors) };
            ptr::null()
        }
    }
}

///\brief Load an image from a file and return it's contents
///
/// if `status` parameter  is null, returns early
///
///
/// @param file: File path, MUST be null terminated
///
/// @param buf: Output buffer, contents of decoding will be written here
///
/// @param buf_size: Buffer size, the size of output buffer
///
/// @param width: Image width, after successful decoding the value stored will be the image width,
/// can be null
///
/// @param height: Image height, after successful decoding, the value stored will be the image height,can be null
///
/// @param depth: Image depth, after successful decoding, the value stored will be the image depth,can be null
///
/// @param channels: Number of channels in the image, after successful decoding, the value stored will be the
/// image channels, can be null
///
/// @param status: Image decoding status, query this before inspecting contents of buf, CANNOT be null
///
/// \returns `1` if everything went well, `-1` on an error (`status` has the reason), and `-2` if
/// `status` is null
#[no_mangle]
pub extern "C" fn zil_imread_into(
    file: *const c_char, output: *mut u8, output_size: usize, width: *mut usize,
    height: *mut usize, depth: *mut ZImageDepth, channels: *mut usize, status: *mut ZStatus,
) -> i64 {
    if status.is_null() {
        return STATUS_IS_NULL;
    }
    // safety: The caller is supposed to uphold this
    let binding = unsafe { CStr::from_ptr(file) }.to_string_lossy();
    let file_cstr = binding.as_ref();

    match std::fs::read(file_cstr) {
        Ok(contents) => zil_imdecode_into(
            contents.as_ptr(),
            contents.len(),
            output,
            output_size,
            width,
            height,
            depth,
            channels,
            status,
        ),
        Err(err) => {
            unsafe { *status = ZStatus::new(err.to_string(), ZStatusType::ZilIoErrors) };
            ERROR
        }
    }
}

/// Read image headers from a file and return common information such as width, height depth and colorspace
///
/// \param file: Null terminated
///
/// \param metadata_storage: Where the details are written, untouched on errors, CANNOT be null
///
/// \param status: Tells why reading failed, CANNOT be null
///
/// \returns `1` if everything went well, `-1` on an error (`status` has the reason), and `-2` if
/// `status` is null
#[no_mangle]
pub extern "C" fn zil_read_headers_from_file(
    file: *const c_char, metadata_storage: *mut ZImageMetadata, status: *mut ZStatus,
) -> i64 {
    if status.is_null() {
        return STATUS_IS_NULL;
    }
    // safety: The caller is supposed to uphold this
    let binding = unsafe { CStr::from_ptr(file) }.to_string_lossy();
    let file_cstr = binding.as_ref();

    match std::fs::read(file_cstr) {
        Ok(bytes) => {
            zil_read_headers_from_memory(bytes.as_ptr(), bytes.len() as _, metadata_storage, status)
        }
        Err(error) => {
            unsafe {
                *status = ZStatus::new(error.to_string(), ZStatusType::ZilIoErrors);
            };
            ERROR
        }
    }
}

/// \brief  Decode image headers  of bytes already in memory
///
/// This reads and returns common image metadata, like width, depth,colorspace
/// it does not attempt to return extra details of images such as exif
///
/// \param image_metadata: Where the details are written, untouched on errors, CANNOT be null
///
/// \returns `1` if everything went well, `-1` on an error (`status` has the reason), and `-2` if
/// `status` is null
#[no_mangle]
pub extern "C" fn zil_read_headers_from_memory(
    input: *const u8, input_size: usize, image_metadata: *mut ZImageMetadata, status: *mut ZStatus,
) -> i64 {
    if status.is_null() {
        return STATUS_IS_NULL;
    }

    unsafe {
        *status = ZStatus::new(
            "Could not decode headers, unknown error",
            ZStatusType::ZilDecodeErrors,
        );
    };
    if input.is_null() || image_metadata.is_null() {
        unsafe {
            *status = ZStatus::new(
                "The input or the metadata storage is null",
                ZStatusType::ZilDecodeErrors,
            )
        };
        return ERROR;
    }
    let contents = unsafe { std::slice::from_raw_parts(input, input_size) };

    match zune_image::utils::decode_info(ZCursor::new(contents)) {
        None => ERROR,
        Some(metadata) => {
            let (w, h) = metadata.dimensions();

            unsafe { *status = ZStatus::okay() };
            unsafe {
                *image_metadata = ZImageMetadata {
                    width: w as u32,
                    height: h as u32,
                    depth: ZImageDepth::from(metadata.depth()),
                    colorspace: ZImageColorspace::from(metadata.colorspace()),
                    format: ZImageFormat::from(
                        metadata.image_format().unwrap_or(ImageFormat::Unknown),
                    ),
                }
            }
            OK
        }
    }
}
///\brief Decode an image already in memory
///
/// This decodes an image loaded to memory, and returns a pointer to the first pixel
///
/// The size of the array is strictly `image_width * image_height * image_depth * channels`
///
/// @param input: Input array of image bytes
/// @param input_size: Input size for the image bytes
/// @param width: Image width, will be filled after decoding with the decoded image width, can be null
/// @param height: Image height, will be filled after decoding with the decoded image height, can be null
/// @param depth: Image depth, will be filled after decoding with the decoded image depth, can be null
/// @param channels: Number of channels, will be filled after decoding with the decoded image channels, can be null
/// @param status: Image status,used to inform the caller if operations were successful, CANNOT be null
///
/// \returns A pointer to the first pixel, free it with `zil_free`. `null` if the image cannot be
/// decoded, `status` then has the reason
///
#[no_mangle]
pub extern "C" fn zil_imdecode(
    input: *const u8, input_size: usize, width: *mut usize, height: *mut usize,
    depth: *mut ZImageDepth, channels: *mut usize, status: *mut ZStatus,
) -> *const c_char {
    if status.is_null() {
        return ptr::null();
    }
    if input.is_null() {
        unsafe { *status = ZStatus::new("Input is null", ZStatusType::ZilDecodeErrors) };
        return ptr::null();
    }
    let contents = unsafe { std::slice::from_raw_parts(input, input_size) };

    let decoded = match read_layout(contents) {
        Ok(decoded) => decoded,
        Err(e) => {
            // safety: We checked above if status is null
            unsafe { *status = ZStatus::new(e.to_string(), ZStatusType::ZilDecodeErrors) };
            return ptr::null();
        }
    };
    let size = decoded.size();

    // zeroed, since a truncated image may not write every pixel
    let output = unsafe { libc::calloc(size.max(1), 1) };
    if output.is_null() {
        unsafe {
            *status = ZStatus::new(
                format!("Malloc failed to allocate buffer with size of {size}"),
                ZStatusType::ZilMallocFailed,
            )
        };
        return ptr::null();
    }
    let buf = unsafe { std::slice::from_raw_parts_mut(output.cast(), size) };
    if !write_decoded(contents, &decoded, buf, width, height, depth, channels, status) {
        // the caller never sees the buffer, status already has the reason
        unsafe { zil_free(output) };
        return ptr::null();
    }
    output.cast_const().cast()
}

/// An image whose headers are read
struct Decoded {
    width: usize,
    height: usize,
    depth: BitDepth,
    colorspace: ColorSpace,
    /// The image, for formats that `imdecode_inner` cannot decode into a buffer
    image: Option<Image>,
}

impl Decoded {
    /// The size of the pixels in bytes
    fn size(&self) -> usize {
        self.width * self.height * self.colorspace.num_components() * self.depth.size_of()
    }
}

/// Read what the pixels of an image will be like
fn read_layout(contents: &[u8]) -> Result<Decoded, ImageErrors> {
    let unreadable = ImageErrors::GenericStr("Could not decode headers");
    let Some((format, data)) = zune_image::codecs::guess_format(ZCursor::new(contents)) else {
        return Err(unreadable);
    };
    match format {
        ImageFormat::JPEG => {
            // the metadata has the colorspace of the file, which is not always the one of the
            // pixels: CMYK files are decoded to RGB
            let mut decoder = JpegDecoder::new(data);
            decoder.decode_headers()?;
            match (decoder.output_dimensions(), decoder.output_colorspace()) {
                (Some((width, height)), Some(colorspace)) => {
                    Ok(Decoded { width, height, depth: BitDepth::Eight, colorspace, image: None })
                }
                _ => Err(unreadable),
            }
        }
        ImageFormat::PNG
        | ImageFormat::PPM
        | ImageFormat::PSD
        | ImageFormat::Farbfeld
        | ImageFormat::QOI
        | ImageFormat::JPEG_XL
        | ImageFormat::HDR
        | ImageFormat::BMP
        | ImageFormat::GIF
        | ImageFormat::TIFF
        | ImageFormat::TGA => {
            let metadata = zune_image::utils::decode_info(data).ok_or(unreadable)?;
            let (width, height) = metadata.dimensions();
            let (depth, colorspace) = (metadata.depth(), metadata.colorspace());
            Ok(Decoded { width, height, depth, colorspace, image: None })
        }
        _ => {
            let image = Image::read(data, DecoderOptions::new_fast())?;
            let (width, height) = image.dimensions();
            let (depth, colorspace) = (image.depth(), image.colorspace());
            Ok(Decoded { width, height, depth, colorspace, image: Some(image) })
        }
    }
}

/// Write the pixels to `buf` and what they are like to the parameters which are not null
///
/// Returns whether that worked, `status` has the reason if not
#[allow(clippy::too_many_arguments)]
fn write_decoded(
    contents: &[u8], decoded: &Decoded, buf: &mut [u8], width: *mut usize, height: *mut usize,
    depth: *mut ZImageDepth, channels: *mut usize, status: *mut ZStatus,
) -> bool {
    let written = guard(status, || match &decoded.image {
        Some(image) => write_frame(image, 0, buf).map(|_| ()),
        None => imdecode_inner(ZCursor::new(contents), buf)
            .map_err(|e| Failure::new(ZStatusType::ZilDecodeErrors, e.to_string())),
    });
    if written.is_none() {
        return false;
    }
    if !width.is_null() {
        unsafe { *width = decoded.width };
    }
    if !height.is_null() {
        unsafe { *height = decoded.height };
    }
    if !depth.is_null() {
        unsafe { *depth = ZImageDepth::from(decoded.depth) };
    }
    if !channels.is_null() {
        unsafe { *channels = decoded.colorspace.num_components() };
    }
    if !status.is_null() {
        unsafe { (*status).status = ZStatusType::ZilOk }
    }
    true
}

/// Decode from a byte array in memory and write pixels to `output`
///
/// Pixels written are strictly `image_width * image_height * image_depth * channels`
///
/// @param input: Input array of image bytes
/// @param input_size: Input size for the image bytes
/// @param output: Output array where to write decoded pixels
/// @param output_size: Size of `output`
/// @param width: Image width, will be filled after decoding with the decoded image width, can be null
/// @param height: Image height, will be filled after decoding with the decoded image height, can be null
/// @param depth: Image depth, will be filled after decoding with the decoded image depth, can be null
/// @param channels: Number of channels, will be filled after decoding with the decoded image channels, can be null
/// @param status: Image status,used to inform the caller if operations were successful
///
/// \returns `1` if everything went well, `-1` on an error (`status` has the reason), and `-2` if
/// `status` is null
#[no_mangle]
pub extern "C" fn zil_imdecode_into(
    input: *const u8, input_size: usize, output: *mut u8, output_size: usize, width: *mut usize,
    height: *mut usize, depth: *mut ZImageDepth, channels: *mut usize, status: *mut ZStatus,
) -> i64 {
    if status.is_null() {
        return STATUS_IS_NULL;
    }

    let contents = unsafe { std::slice::from_raw_parts(input, input_size) };
    // Safety the caller is supposed to uphold this
    let buf = unsafe { std::slice::from_raw_parts_mut(output, output_size) };

    let decoded = match read_layout(contents) {
        Ok(decoded) => decoded,
        Err(e) => {
            // safety: We checked above if status is null
            unsafe { *status = ZStatus::new(e.to_string(), ZStatusType::ZilDecodeErrors) };
            return ERROR;
        }
    };
    let size = decoded.size();

    // the buffer has to be that big
    if buf.len() < size {
        let msg = format!("Expected buffer of size {},but found {}", size, buf.len());
        // safety, we checked above if status is null
        unsafe { *status = ZStatus::new(msg, ZStatusType::ZilNotEnoughSpaceInDest) };
        return ERROR;
    }
    if write_decoded(contents, &decoded, buf, width, height, depth, channels, status) {
        OK
    } else {
        ERROR
    }
}

fn imdecode_inner<T>(data: T, output: &mut [u8]) -> Result<(), ImageErrors>
where
    T: ZByteReaderTrait,
{
    if let Some((im_format, data)) = zune_image::codecs::guess_format(data) {
        match im_format {
            ImageFormat::JPEG => {
                // just write into buffer
                let mut decoder = JpegDecoder::new(data);
                decoder.decode_into(output)?;
            }
            ImageFormat::PNG => {
                // the caller reads 16 bit samples as uint16_t
                let endian = if cfg!(target_endian = "little") {
                    ByteEndian::LE
                } else {
                    ByteEndian::BE
                };
                let options = DecoderOptions::default().set_byte_endian(endian);
                let mut decoder = PngDecoder::new_with_options(data, options);
                decoder.decode_into(output)?;
            }
            ImageFormat::PPM => {
                let mut decoder = PPMDecoder::new(data);
                decoder.decode_headers()?;
                let (w, h) = decoder.dimensions().unwrap();
                let color = decoder.colorspace().unwrap();
                let depth = decoder.bit_depth().unwrap().size_of();
                let size = w * h * color.num_components() * depth;

                if output.len() < size {
                    return Err(ImageErrors::GenericString(format!(
                        "Too small of output buffer, expected {} but found {} ",
                        size,
                        output.len()
                    )));
                }

                match decoder.decode()? {
                    DecodingResult::U8(bytes) => output[..size].copy_from_slice(&bytes[..]),
                    DecodingResult::U16(bytes) => {
                        // alias u16 to u8
                        // SAFETY: u8 can alias everything
                        let (_, b, _) = unsafe { bytes.align_to::<u8>() };
                        output[..size].copy_from_slice(&b[..size]);
                    }
                    DecodingResult::F32(bytes) => {
                        // alias u16 to u8
                        // SAFETY: u8 can alias everything
                        let (_, b, _) = unsafe { bytes.align_to::<u8>() };
                        output[..size].copy_from_slice(&b[..size]);
                    }
                    _ => unreachable!(),
                }
            }
            ImageFormat::PSD => {
                let mut decoder = PSDDecoder::new(data);
                decoder.decode_headers()?;
                let (w, h) = decoder.dimensions().unwrap();
                let color = decoder.colorspace().unwrap();
                let depth = decoder.bit_depth().unwrap().size_of();
                let size = w * h * color.num_components() * depth;

                if output.len() < size {
                    return Err(ImageErrors::GenericString(format!(
                        "Too small of output buffer, expected {} but found {} ",
                        size,
                        output.len()
                    )));
                }

                match decoder.decode()? {
                    DecodingResult::U8(bytes) => output[..size].copy_from_slice(&bytes[..]),
                    DecodingResult::U16(bytes) => {
                        // alias u16 to u8
                        // SAFETY: u8 can alias everything
                        let (_, b, _) = unsafe { bytes.align_to::<u8>() };
                        output[..size].copy_from_slice(&b[..size]);
                    }
                    DecodingResult::F32(bytes) => {
                        // alias u16 to u8
                        // SAFETY: u8 can alias everything
                        let (_, b, _) = unsafe { bytes.align_to::<u8>() };
                        output[..size].copy_from_slice(&b[..size]);
                    }
                    _ => unreachable!(),
                }
            }
            ImageFormat::Farbfeld => {
                let mut decoder = FarbFeldDecoder::new(data);

                let (a, output_buf, c) = unsafe { output.align_to_mut() };

                if !a.is_empty() || !c.is_empty() {
                    // misalignment
                    return Err(ImageErrors::GenericStr("Buffer misalignment"));
                }
                decoder
                    .decode_into(output_buf)
                    .map_err(|x| ImageErrors::GenericString(format!("{x:?}")))?;
            }
            ImageFormat::QOI => {
                // just write into buffer
                let mut decoder = QoiDecoder::new(data);
                decoder
                    .decode_headers()
                    .map_err(|x| ImageErrors::GenericString(format!("{x:?}")))?;
                // the decoder treats the whole slice as image pixels, so only hand it
                // the bytes of the image, `output` may be larger
                let size = decoder.output_buffer_size().unwrap();
                if output.len() < size {
                    return Err(ImageErrors::GenericString(format!(
                        "Too small of output buffer, expected {} but found {} ",
                        size,
                        output.len()
                    )));
                }
                let output = &mut output[..size];

                decoder
                    .decode_into(output)
                    .map_err(|x| ImageErrors::GenericString(format!("{x:?}")))?;
            }
            ImageFormat::JPEG_XL => {
                let decoder = zune_image::codecs::jpeg_xl::jxl_oxide::JxlImage::builder()
                    .read(ZReader::new(data))
                    .map_err(|x| ImageErrors::GenericString(x.to_string()))?;

                let render = decoder
                    .render_frame(0)
                    .map_err(|x| ImageErrors::GenericString(x.to_string()))?;

                let (a, f32_buf, c) = unsafe { output.align_to_mut() };

                if !(a.is_empty() && c.is_empty()) {
                    // misalignment
                    return Err(ImageErrors::GenericStr("Buffer misalignment"));
                }

                let im_plannar = render.image_all_channels();
                let buf_len = im_plannar.buf().len();

                if buf_len > f32_buf.len() {
                    return Err(ImageErrors::GenericStr(
                        "Too small of a buffer for jxl output",
                    ));
                }
                f32_buf[..buf_len].copy_from_slice(im_plannar.buf())
            }
            ImageFormat::HDR => {
                let mut decoder = HdrDecoder::new(data);

                let (a, f32_buf, c) = unsafe { output.align_to_mut() };

                if !(a.is_empty() && c.is_empty()) {
                    // misalignment
                    return Err(ImageErrors::GenericStr("Buffer misalignment"));
                }
                decoder.decode_into(f32_buf)?
            }
            ImageFormat::BMP => {
                let mut decoder = BmpDecoder::new(data);

                decoder.decode_into(output)?
            }
            ImageFormat::GIF => {
                // the first frame
                let mut decoder = GifDecoder::new(data);
                decoder.decode_into(output)?;
            }
            ImageFormat::TIFF => {
                // the page and the size that reading the headers reported
                let mut decoder = TiffDecoder::new(data);
                DecodeInto::decode_into(&mut decoder, output)?;
            }
            ImageFormat::TGA => {
                let mut decoder = TgaDecoder::new(data);
                decoder.decode_into(output)?;
            }
            // read_layout decodes these
            _ => return Err(ImageErrors::ImageDecoderNotImplemented(im_format)),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;
    use std::ptr::null_mut;

    use zune_core::bytestream::ZCursor;
    use zune_image::codecs::qoi::QoiDecoder;

    use super::{imdecode_inner, zil_imdecode, zil_imread};
    use crate::enums::ZImageDepth;
    use crate::errno::{zil_status_code, zil_status_free, zil_status_new, zil_status_ok, ZStatusType};
    use crate::utils::zil_free;

    const DICE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-images/qoi/dice.qoi");

    /// Both allocating functions must return the decoded pixels
    #[test]
    fn imread_and_imdecode_return_the_pixels() {
        let data = std::fs::read(DICE).unwrap();
        let expected = QoiDecoder::new(ZCursor::new(&data)).decode().unwrap();
        let path = CString::new(DICE).unwrap();

        for from_file in [true, false] {
            let (mut w, mut h, mut channels) = (0, 0, 0);
            let mut depth = ZImageDepth::ZilUnknownDepth;
            let status = unsafe { zil_status_new() };
            let pixels = if from_file {
                zil_imread(path.as_ptr(), &mut w, &mut h, &mut depth, &mut channels, status)
            } else {
                zil_imdecode(
                    data.as_ptr(), data.len(), &mut w, &mut h, &mut depth, &mut channels, status,
                )
            };
            assert!(zil_status_ok(status));
            assert!(!pixels.is_null());
            let size = w * h * channels * depth as usize;
            assert_eq!(size, expected.len());
            let slice = unsafe { std::slice::from_raw_parts(pixels.cast::<u8>(), size) };
            assert!(slice == expected, "from_file: {from_file}");
            unsafe { zil_free(pixels.cast_mut().cast()) };
            zil_status_free(status);
        }
    }

    /// Failures return null and leave the reason in the status
    #[test]
    fn failures_return_null() {
        let null = null_mut();
        let status = unsafe { zil_status_new() };
        let missing = CString::new("/no/such/image.png").unwrap();
        assert!(zil_imread(missing.as_ptr(), null, null, null_mut(), null, status).is_null());
        assert!(zil_status_code(status) == ZStatusType::ZilIoErrors);

        let garbage = [0_u8; 64];
        assert!(zil_imdecode(garbage.as_ptr(), 64, null, null, null_mut(), null, status).is_null());
        assert!(zil_status_code(status) == ZStatusType::ZilDecodeErrors);

        // the headers are fine, the pixels are not: the buffer exists by then
        let png = concat!(env!("CARGO_MANIFEST_DIR"), "/test-images/basn0g01.png");
        let mut png = std::fs::read(png).unwrap();
        let idat = png.windows(4).position(|x| x == b"IDAT").unwrap();
        png[idat + 4..idat + 12].fill(0xff);
        let pixels =
            zil_imdecode(png.as_ptr(), png.len(), null, null, null_mut(), null, status);
        assert!(pixels.is_null());
        assert!(!zil_status_ok(status));
        zil_status_free(status);
    }

    #[test]
    fn imdecode_decodes_qoi() {
        let data = std::fs::read(DICE).unwrap();

        let expected = QoiDecoder::new(ZCursor::new(&data)).decode().unwrap();

        let mut output = vec![0_u8; expected.len()];
        imdecode_inner(ZCursor::new(&data), &mut output).unwrap();
        assert!(output == expected, "QOI pixels differ from QoiDecoder");

        // zil_imdecode_into accepts output buffers larger than the image
        let mut output = vec![0_u8; expected.len() + 64];
        imdecode_inner(ZCursor::new(&data), &mut output).unwrap();
        assert!(output[..expected.len()] == expected[..], "QOI pixels differ from QoiDecoder");
    }
}
