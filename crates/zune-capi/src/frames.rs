//! Frames of animated images

use crate::errno::{ZStatus, ZStatusType};
use crate::image::write_frame;
use crate::utils::{guard, image_mut, image_ref, Failure};
use crate::ZImage;

/// The number of frames in an image: 1 for still images, more for animated ones, 0 if it is null
#[no_mangle]
pub extern "C" fn zil_zimg_frames_len(image: *const ZImage) -> usize {
    unsafe { image.as_ref() }.map_or(0, |image| image.frames_len())
}

/// Write the pixels of a frame to an array, like `zil_zimg_write_to_output`
///
/// \param image: A non-null image instance
/// \param frame: The index of the frame, from 0
/// \param output: Where to write the pixels, interleaved
/// \param output_size: The size of `output` in bytes, at least `zil_zimg_get_out_buffer_size`
/// \param status: Reports whether it was successful
///
/// \returns The number of bytes written, 0 on errors
#[no_mangle]
pub extern "C" fn zil_zimg_write_frame_to_output(
    image: *const ZImage, frame: usize, output: *mut u8, output_size: usize, status: *mut ZStatus
) -> usize {
    guard(status, || {
        let image = image_ref(image)?;
        if output.is_null() {
            return Err(Failure::new(ZStatusType::ZilNotEnoughSpaceInDest, "The output is null"));
        }
        write_frame(image, frame, unsafe { std::slice::from_raw_parts_mut(output, output_size) })
    })
    .unwrap_or(0)
}

/// Get how long a frame is displayed, `numerator / denominator` seconds
///
/// \param image: A non-null image instance
/// \param frame: The index of the frame, from 0
/// \param numerator: The numerator is written here, CANNOT be null
/// \param denominator: The denominator is written here, CANNOT be null
/// \param status: Reports whether it was successful
#[no_mangle]
pub extern "C" fn zil_zimg_frame_delay(
    image: *const ZImage, frame: usize, numerator: *mut usize, denominator: *mut usize,
    status: *mut ZStatus
) {
    guard(status, || {
        let image = image_ref(image)?;
        let frame = image.frames_ref().get(frame).ok_or_else(|| no_frame(image, frame))?;
        if numerator.is_null() || denominator.is_null() {
            return Err(Failure::new(ZStatusType::ZilGeneric, "The delay's storage is null"));
        }
        unsafe {
            *numerator = frame.numerator();
            *denominator = frame.denominator();
        }
        Ok(())
    });
}

/// Set how long a frame is displayed, `numerator / denominator` seconds
#[no_mangle]
pub extern "C" fn zil_zimg_set_frame_delay(
    image: *mut ZImage, frame: usize, numerator: usize, denominator: usize, status: *mut ZStatus
) {
    guard(status, || {
        let image = image_mut(image)?;
        if frame >= image.frames_len() {
            return Err(no_frame(image, frame));
        }
        image.frames_mut()[frame].set_duration(numerator, denominator);
        Ok(())
    });
}

/// Add the first frame of another image to the end of an image, making it animated
///
/// \param image: The image to add a frame to
/// \param frame: The image to take the frame from, which is copied. It needs the same
/// dimensions, depth and colorspace
/// \param numerator: The frame is displayed for `numerator / denominator` seconds
/// \param denominator: See `numerator`
/// \param status: Reports whether it was successful, `image` is unchanged if not
#[no_mangle]
pub extern "C" fn zil_zimg_push_frame(
    image: *mut ZImage, frame: *const ZImage, numerator: usize, denominator: usize,
    status: *mut ZStatus
) {
    guard(status, || {
        let source = image_ref(frame)?;
        let colorspace = source.colorspace();
        let mut frame = source.frames_ref()[0].clone();
        let image = image_mut(image)?;
        if (colorspace, source.dimensions()) != (image.colorspace(), image.dimensions()) {
            return Err(Failure::new(
                ZStatusType::ZilImageOperationError,
                "The frame and the image differ in dimensions or colorspace"
            ));
        }
        frame.set_duration(numerator, denominator);
        image.push_frame(frame)?;
        Ok(())
    });
}

/// How many times an animation plays, 0 for forever, or -1 if the image doesn't say
#[no_mangle]
pub extern "C" fn zil_zimg_loop_count(image: *const ZImage) -> i64 {
    unsafe { image.as_ref() }
        .and_then(|image| image.metadata().loop_count())
        .map_or(-1, i64::from)
}

/// Set how many times an animation plays, 0 for forever
#[no_mangle]
pub extern "C" fn zil_zimg_set_loop_count(image: *mut ZImage, loop_count: u32) {
    if let Some(image) = unsafe { image.as_mut() } {
        image.metadata_mut().set_loop_count(Some(loop_count));
    }
}

fn no_frame(image: &ZImage, frame: usize) -> Failure {
    let message = format!("There is no frame {frame}, the image has {}", image.frames_len());
    Failure::new(ZStatusType::ZilGeneric, message)
}
