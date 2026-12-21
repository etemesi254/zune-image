//! Metadata of an image and the channel mask

use std::ffi::c_char;
use std::ptr;

use zune_image::channel_mask::ChannelMask;

use crate::enums::ZImageFormat;
use crate::errno::{ZStatus, ZStatusType};
use crate::utils::{guard, slice, string, string_to_malloc, Failure};
use crate::ZImage;

fn existing<'a>(image: *mut ZImage) -> Result<&'a mut ZImage, Failure> {
    unsafe { image.as_mut() }
        .ok_or_else(|| Failure::new(ZStatusType::ZilImageIsNull, "Image is null"))
}

/// The format an image was decoded from, `ZilUnknownFormat` if it wasn't
#[no_mangle]
pub extern "C" fn zil_zimg_format(image: *const ZImage) -> ZImageFormat {
    unsafe { image.as_ref() }
        .and_then(|image| image.metadata().image_format())
        .map_or(ZImageFormat::ZilUnknownFormat, ZImageFormat::from)
}

/// How many bits a sample had in the file, such as 10 or 12, or 0 if that is not known. The
/// samples of the image always use the full range of its depth
#[no_mangle]
pub extern "C" fn zil_zimg_source_bits(image: *const ZImage) -> u8 {
    unsafe { image.as_ref() }
        .and_then(|image| image.metadata().source_bits())
        .unwrap_or(0)
}

/// Whether the color channels are multiplied by alpha, see `zil_imgproc_premultiply_alpha`
#[no_mangle]
pub extern "C" fn zil_zimg_is_premultiplied(image: *const ZImage) -> bool {
    unsafe { image.as_ref() }.is_some_and(|image| image.metadata().is_premultiplied_alpha())
}

/// The embedded ICC profile
///
/// \param image: The image
/// \param size: The size of the profile is written here, 0 if there is none. CANNOT be null
///
/// \returns The profile, or null if there is none. It belongs to the image: don't free it, and
/// don't use it after changing or freeing the image
#[no_mangle]
pub extern "C" fn zil_zimg_icc_profile(image: *const ZImage, size: *mut usize) -> *const u8 {
    let icc = unsafe { image.as_ref() }.and_then(|image| image.metadata().icc_chunk());
    if size.is_null() {
        return ptr::null();
    }
    unsafe { *size = icc.map_or(0, Vec::len) };
    icc.map_or(ptr::null(), |icc| icc.as_ptr())
}

/// Embed an ICC profile, without converting any pixels. To convert them use
/// `zil_imgproc_icc_transform`
///
/// \param image: The image
/// \param icc: The profile, which is copied. Null removes the embedded one
/// \param size: The size of the profile in bytes
/// \param status: Reports whether it was successful
#[no_mangle]
pub extern "C" fn zil_zimg_set_icc_profile(
    image: *mut ZImage, icc: *const u8, size: usize, status: *mut ZStatus
) {
    guard(status, || {
        let metadata = existing(image)?.metadata_mut();
        if icc.is_null() {
            metadata.remove_icc_chunk();
        } else {
            metadata.set_icc_chunk(slice(icc, size, "The profile")?.to_vec());
        }
        Ok(())
    });
}

/// The EXIF orientation, 1 to 8, or 0 if there is none. `zil_imgproc_auto_orient` applies it
#[no_mangle]
pub extern "C" fn zil_zimg_orientation(image: *const ZImage) -> u8 {
    unsafe { image.as_ref() }
        .and_then(|image| image.metadata().orientation())
        .unwrap_or(0)
}

/// The number of EXIF fields an image has
#[no_mangle]
pub extern "C" fn zil_zimg_exif_len(image: *const ZImage) -> usize {
    unsafe { image.as_ref() }.map_or(0, |image| image.metadata().exif_strings().len())
}

/// The name of an EXIF field, such as `ExposureTime`
///
/// \param image: The image
/// \param index: The index of the field, less than `zil_zimg_exif_len`
///
/// \returns The name, free it with `zil_free`. Null if there is no such field
#[no_mangle]
pub extern "C" fn zil_zimg_exif_tag(image: *const ZImage, index: usize) -> *mut c_char {
    guard(ptr::null_mut(), || {
        let fields = unsafe { image.as_ref() }.map(|image| image.metadata().exif_strings());
        match fields.and_then(|fields| fields.into_iter().nth(index)) {
            Some((tag, _)) => string_to_malloc(&tag),
            None => Ok(ptr::null_mut())
        }
    })
    .unwrap_or(ptr::null_mut())
}

/// The value of an EXIF field as text, such as `1/200 s`
///
/// \param image: The image
/// \param tag: The name of the field, such as `ExposureTime`
///
/// \returns The value, free it with `zil_free`. Null if there is no such field
#[no_mangle]
pub extern "C" fn zil_zimg_exif_value(image: *const ZImage, tag: *const c_char) -> *mut c_char {
    guard(ptr::null_mut(), || {
        let tag = string(tag, "The tag")?;
        let fields = unsafe { image.as_ref() }.map(|image| image.metadata().exif_strings());
        match fields.and_then(|fields| fields.into_iter().find(|(name, _)| name == tag)) {
            Some((_, value)) => string_to_malloc(&value),
            None => Ok(ptr::null_mut())
        }
    })
    .unwrap_or(ptr::null_mut())
}

/// Limit later operations to some channels, like ImageMagick's `-channel`
///
/// \param image: The image
/// \param channels: Letters (`"R"`, `"GB"`, `"RGBA"`, `"CMYK"`), names (`"red"`, `"alpha"`,
/// `"all"`, ...) or channel numbers (`"0,2"`). Null selects every channel again
/// \param status: Reports whether `channels` was understood
#[no_mangle]
pub extern "C" fn zil_zimg_set_channel_mask(
    image: *mut ZImage, channels: *const c_char, status: *mut ZStatus
) {
    guard(status, || {
        let image = existing(image)?;
        let mask = if channels.is_null() {
            ChannelMask::ALL
        } else {
            ChannelMask::parse(string(channels, "The mask")?)
                .map_err(|e| Failure::new(ZStatusType::ZilGeneric, e))?
        };
        image.set_channel_mask(mask);
        Ok(())
    });
}

/// The channels operations may change, as text that `zil_zimg_set_channel_mask` accepts
///
/// \returns The mask, `all` when none is set. Free it with `zil_free`. Null if the image is null
#[no_mangle]
pub extern "C" fn zil_zimg_channel_mask(image: *const ZImage) -> *mut c_char {
    guard(ptr::null_mut(), || match unsafe { image.as_ref() } {
        Some(image) => string_to_malloc(&image.channel_mask().to_string()),
        None => Ok(ptr::null_mut())
    })
    .unwrap_or(ptr::null_mut())
}
