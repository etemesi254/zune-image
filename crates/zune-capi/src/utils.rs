use std::ffi::{c_char, c_void, CStr, CString};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr::null_mut;

use libc::size_t;
use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::ZCursor;
use zune_image::codecs::ImageFormat;
use zune_image::errors::ImageErrors;

use crate::enums::ZImageFormat;
use crate::errno::{ZStatus, ZStatusType};
use crate::ZImage;

/// An error on its way to a `ZStatus`
pub(crate) struct Failure(pub ZStatusType, pub String);

impl Failure {
    pub(crate) fn new(status: ZStatusType, message: impl Into<String>) -> Failure {
        Failure(status, message.into())
    }
}

impl From<ImageErrors> for Failure {
    fn from(error: ImageErrors) -> Self {
        Failure(ZStatusType::ZilImageOperationError, error.to_string())
    }
}

/// Run `f` and write its error to `status`, if there is one and `status` is not null.
///
/// Panics become errors too: they must not cross into C, where they would end the process.
/// The status is left alone on success, so that several calls can be checked once.
pub(crate) fn guard<T>(
    status: *mut ZStatus, f: impl FnOnce() -> Result<T, Failure>
) -> Option<T> {
    let result = catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|panic| {
        let message = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("unknown reason");
        Err(Failure::new(ZStatusType::ZilGeneric, format!("Internal error: {message}")))
    });
    match result {
        Ok(value) => Some(value),
        Err(Failure(code, message)) => {
            if !status.is_null() {
                // a message with a nul byte cannot be passed on
                unsafe { *status = ZStatus::new(message.replace('\0', " "), code) };
            }
            None
        }
    }
}

/// The image behind a pointer
pub(crate) fn image_ref<'a>(image: *const ZImage) -> Result<&'a ZImage, Failure> {
    let image = unsafe { image.as_ref() }
        .ok_or_else(|| Failure::new(ZStatusType::ZilImageIsNull, "Image is null"))?;
    // what zil_zimg_new creates, until something is decoded into it
    if image.frames_len() == 0 || image.depth() == BitDepth::Unknown {
        return Err(Failure::new(ZStatusType::ZilImageIsNull, "Image has no pixels"));
    }
    Ok(image)
}

/// The image behind a pointer
pub(crate) fn image_mut<'a>(image: *mut ZImage) -> Result<&'a mut ZImage, Failure> {
    image_ref(image)?;
    Ok(unsafe { &mut *image })
}

/// The images in an array of pointers
pub(crate) fn image_list<'a>(
    images: *const *const ZImage, count: usize
) -> Result<Vec<&'a ZImage>, Failure> {
    slice(images, count, "The array of images")?
        .iter()
        .map(|image| image_ref(*image))
        .collect()
}

/// The elements a pointer and a length describe
pub(crate) fn slice<'a, T>(ptr: *const T, length: usize, what: &str) -> Result<&'a [T], Failure> {
    if ptr.is_null() {
        return Err(Failure::new(ZStatusType::ZilGeneric, format!("{what} is null")));
    }
    Ok(unsafe { std::slice::from_raw_parts(ptr, length) })
}

/// A nul-terminated UTF-8 string
pub(crate) fn string<'a>(ptr: *const c_char, what: &str) -> Result<&'a str, Failure> {
    if ptr.is_null() {
        return Err(Failure::new(ZStatusType::ZilGeneric, format!("{what} is null")));
    }
    unsafe { CStr::from_ptr(ptr) }
        .to_str()
        .map_err(|_| Failure::new(ZStatusType::ZilGeneric, format!("{what} is not UTF-8")))
}

/// Copy bytes to memory that `zil_free` frees
pub(crate) fn to_malloc(bytes: &[u8]) -> Result<*mut u8, Failure> {
    let output = unsafe { libc::malloc(bytes.len().max(1)) }.cast::<u8>();
    if output.is_null() {
        return Err(Failure::new(
            ZStatusType::ZilMallocFailed,
            format!("Malloc failed to allocate buffer with size of {}", bytes.len())
        ));
    }
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), output, bytes.len()) };
    Ok(output)
}

/// Copy a string to memory that `zil_free` frees
pub(crate) fn string_to_malloc(string: &str) -> Result<*mut c_char, Failure> {
    let string = CString::new(string.replace('\0', " ")).unwrap_or_default();
    Ok(to_malloc(string.as_bytes_with_nul())?.cast())
}

/// The format to save a file in, from its extension
///
/// \param file: A path or file name, e.g. `photo.png`
///
/// \returns The format, or `ZilUnknownFormat` if there is no encoder for the extension
#[no_mangle]
pub extern "C" fn zil_format_from_extension(file: *const c_char) -> ZImageFormat {
    let Ok(file) = string(file, "The file") else {
        return ZImageFormat::ZilUnknownFormat;
    };
    // the whole name if it has no dot, so that "png" works too
    let extension = file.rsplit('.').next().unwrap_or(file).to_ascii_lowercase();
    ImageFormat::encoder_for_extension(extension)
        .map_or(ZImageFormat::ZilUnknownFormat, ZImageFormat::from)
}

/// \brief Guess the format of an image
///
/// This function inspects the first few bytes of an image file
/// to determine the actual image codec the file is in
///
/// If the format cannot be deduced or it's unknown returns `ZImageFormat::ZilUnknownDepth`
///
/// @param bytes: A memory address containing image data, must point to a valid memory address
/// @param size: Size of the bytes parameter, must not exceed `bytes` length
///
/// @returns ZImageFormat the image format of the bytes, or ZImageFormat::ZilUnknownDepth if the image is unknown
///
#[no_mangle]
pub unsafe extern "C" fn zil_guess_format(bytes: *const u8, size: usize) -> ZImageFormat {
    let slice = unsafe { std::slice::from_raw_parts(bytes, size) };

    match zune_image::codecs::guess_format(ZCursor::new(slice)) {
        None => ZImageFormat::ZilUnknownFormat,
        Some((format, _)) => ZImageFormat::from(format)
    }
}
/// Allocate a region of memory
///
/// This uses libc's malloc hence on most platforms it should be the system allocator
///
/// \param size: Memory size
#[no_mangle]
pub unsafe extern "C" fn zil_malloc(size: size_t) -> *mut c_void {
    unsafe { libc::malloc(size) }
}

/// Free a memory region that was allocated by zil_malloc or internally by the library
///
/// E.g. free a pointer returned by `zil_imread`
///
/// \param ptr: A pointer allocated by `zil_malloc`
///
#[no_mangle]
pub unsafe extern "C" fn zil_free(ptr: *mut c_void) {
    assert!(!ptr.is_null(), "Trying to free a null ptr!!");
    if !ptr.is_null() {
        unsafe { libc::free(ptr) };
        // set it to be null
    }
}

/// Free a memory region that was allocated by zil_malloc or internally by the and set it to null
///
/// E.g. free a pointer returned by `zil_imread`
///
/// \param ptr: A pointer allocated by `zil_malloc`
#[no_mangle]
pub unsafe extern "C" fn zil_free_and_null(ptr: *mut *mut c_void) {
    if !ptr.is_null() {
        unsafe {
            let deref_ptr = *ptr;
            zil_free(deref_ptr);
            *ptr = null_mut()
        }
    }
}
