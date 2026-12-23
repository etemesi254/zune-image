//! Tests of the API as C code uses it

use std::ffi::{CStr, CString};
use std::ptr::{null, null_mut};

use crate::enums::*;
use crate::errno::*;
use crate::frames::*;
use crate::image::*;
use crate::improc::*;
use crate::imread::*;
use crate::metadata::*;
use crate::options::*;
use crate::utils::*;
use crate::ZImage;

const IMAGES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-images/");

/// A status that must be okay at the end of a test
struct Status(*mut ZStatus);

impl Status {
    fn new() -> Status {
        Status(unsafe { zil_status_new() })
    }
    #[track_caller]
    fn ok(&self) {
        let message = unsafe { CStr::from_ptr(zil_status_message(self.0)) };
        assert!(zil_status_ok(self.0), "{message:?}");
    }
    #[track_caller]
    fn failed(&self) {
        assert!(!zil_status_ok(self.0));
    }
}

impl Drop for Status {
    fn drop(&mut self) {
        zil_status_free(self.0);
    }
}

fn path(file: &str) -> CString {
    CString::new(format!("{IMAGES}{file}")).unwrap()
}

fn open(file: &str) -> *mut ZImage {
    let status = Status::new();
    let image = zil_zimg_new();
    zil_zimg_open(path(file).as_ptr(), image, status.0);
    status.ok();
    image
}

fn pixels(image: *const ZImage) -> Vec<u8> {
    let status = Status::new();
    // u32 for the alignment
    let size = zil_zimg_get_out_buffer_size(image, status.0);
    let mut buffer = vec![0_u32; size.div_ceil(4)];
    assert_eq!(zil_zimg_write_to_output(image, buffer.as_mut_ptr().cast(), size, status.0), size);
    status.ok();
    buffer.iter().flat_map(|x| x.to_ne_bytes()).take(size).collect()
}

fn size(image: *const ZImage) -> (usize, usize) {
    unsafe { (*image).dimensions() }
}

/// `zil_imread` has its own path for most formats, which must agree with `zil_zimg_open`: on
/// the pixels, and on how many channels and bytes there are
#[test]
fn imread_and_open_agree() {
    for file in [
        "jpeg/Kiara_limited_progressive_four_components.jpg", // decodes to fewer channels
        "png/msn_photo.png",                                  // 16 bit
        "white/rgb_12.jp2",
        "white/rgb_8.heic",
        "white/rgb_16.jxl",
        "webp/anim_5f.webp",
        "gif/anim_tiny_64x64_120f.gif",
        "qoi/dice.qoi",
    ] {
        let status = Status::new();
        let (mut w, mut h, mut channels) = (0, 0, 0);
        let mut depth = ZImageDepth::ZilUnknownDepth;
        let name = path(file);
        let read = zil_imread(name.as_ptr(), &mut w, &mut h, &mut depth, &mut channels, status.0);
        status.ok();
        let image = open(file);
        let expected = pixels(image);
        assert_eq!((w, h), size(image), "{file}");
        assert_eq!(w * h * channels * depth as usize, expected.len(), "{file}");
        let read_pixels = unsafe { std::slice::from_raw_parts(read.cast::<u8>(), expected.len()) };
        assert!(read_pixels == expected, "{file}");
        assert!(read_pixels.iter().any(|x| *x != 0), "{file} is black");
        unsafe { zil_free(read.cast_mut().cast()) };
        zil_zimg_free(image);
    }
}

#[test]
fn lengths_are_in_samples() {
    let rgb = ZImageColorspace::ZilRGB;
    let (a, b) = ([7_u16; 12], [0.5_f32; 12]);
    for image in [
        zil_zimg_from_u16(a.as_ptr(), 12, 2, 2, rgb),
        zil_zimg_from_f32(b.as_ptr(), 12, 2, 2, rgb),
        zil_zimg_from_bands(a.as_ptr().cast(), 12, 2, 1, 6, ZImageDepth::ZilU16),
    ] {
        assert!(!image.is_null());
        zil_zimg_free(image);
    }
    assert!(zil_zimg_from_u16(a.as_ptr(), 11, 2, 2, rgb).is_null());
    assert!(zil_zimg_from_u8(null(), 12, 2, 2, rgb).is_null());
}

/// Errors, and images nothing was opened into, must not end the process
#[test]
fn errors_go_to_the_status() {
    let empty = zil_zimg_new();
    let runs: [fn(*mut ZImage, *mut ZStatus); 5] = [
        |i, s| zil_imgproc_invert(i, s),
        |i, s| {
            zil_zimg_get_out_buffer_size(i, s);
        },
        |i, s| zil_zimg_write_to_disk(c"/tmp/zil-never-written.png".as_ptr(), i, s),
        |i, s| {
            zil_imgproc_ssim(i, i, s);
        },
        |_, s| zil_imgproc_invert(null_mut(), s),
    ];
    for run in runs {
        let status = Status::new();
        run(empty, status.0);
        status.failed();
        // a null status is allowed too
        run(empty, null_mut());
    }
    zil_zimg_free(empty);

    // median has no f32 version
    let image = zil_zimg_fill(0.5, 8, 8, ZImageColorspace::ZilRGB, ZImageDepth::ZilF32);
    let status = Status::new();
    zil_imgproc_median_blur(image, 1, status.0);
    status.failed();
    let status = Status::new();
    zil_imgproc_composite(image, image, ZCompositeMethod::ZilCompositeOver, 0, 0, status.0);
    status.failed();
    zil_zimg_free(image);
}

#[test]
fn channel_masks_are_respected() {
    let status = Status::new();
    let image = zil_zimg_fill(10.0, 2, 2, ZImageColorspace::ZilRGB, ZImageDepth::ZilU8);
    zil_zimg_set_channel_mask(image, c"G".as_ptr(), status.0);
    zil_imgproc_invert(image, status.0);
    status.ok();
    assert_eq!(pixels(image)[..3], [10, 245, 10]);
    let mask = zil_zimg_channel_mask(image);
    assert_eq!(unsafe { CStr::from_ptr(mask) }, c"G");
    unsafe { zil_free(mask.cast()) };
    zil_zimg_set_channel_mask(image, null(), status.0);
    zil_imgproc_invert(image, status.0);
    assert_eq!(pixels(image)[..3], [245, 10, 245]);
    zil_zimg_free(image);
}

/// Needs the `exif` feature of zune-imageprocs
#[test]
fn auto_orient_turns_the_image() {
    // rewrite the orientation of a file, which is 1, to 6
    let mut file = std::fs::read(format!("{IMAGES}jpeg/2029.jpg")).unwrap();
    let little_endian = [0x12, 0x01, 3, 0, 1, 0, 0, 0, 1, 0];
    let big_endian = [0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 1];
    let find = |tag: &[u8]| file.windows(10).position(|x| x == tag);
    let value = find(&little_endian).map(|i| i + 8).or(find(&big_endian).map(|i| i + 9)).unwrap();
    file[value] = 6;

    let status = Status::new();
    let image = zil_zimg_new();
    zil_zimg_read_from_memory(file.as_ptr(), file.len(), image, status.0);
    assert_eq!((size(image), zil_zimg_orientation(image)), ((388, 477), 6));
    zil_imgproc_auto_orient(image, status.0);
    status.ok();
    assert_eq!((size(image), zil_zimg_orientation(image)), ((477, 388), 1));
    zil_zimg_free(image);
}

#[test]
fn options_reach_the_codecs() {
    let status = Status::new();
    let decoder = zil_decoder_options_new();
    zil_decoder_options_set_jpeg_scale(decoder, ZJpegScale::ZilJpegHalf);
    let image = zil_zimg_new();
    let file = path("jpeg/2029.jpg");
    zil_zimg_open_with_options(file.as_ptr(), image, decoder, status.0);
    status.ok();
    assert_eq!(size(image), (194, 239));

    let encoder = zil_encoder_options_new();
    let sizes = [10, 95].map(|quality| {
        zil_encoder_options_set_quality(encoder, quality);
        let mut size = 0;
        let jpeg =
            zil_zimg_write_to_memory(image, ZImageFormat::ZilJPEG, encoder, &mut size, status.0);
        assert!(unsafe { zil_guess_format(jpeg, size) } == ZImageFormat::ZilJPEG);
        unsafe { zil_free(jpeg.cast()) };
        size
    });
    assert!(sizes[0] < sizes[1]);

    zil_decoder_options_set_max_dimensions(decoder, 100, 100);
    zil_zimg_open_with_options(file.as_ptr(), image, decoder, status.0);
    status.failed();
    zil_zimg_free(image);
    zil_decoder_options_free(decoder);
    zil_encoder_options_free(encoder);
}

#[test]
fn animations_round_trip() {
    let status = Status::new();
    let fill = |value, w| zil_zimg_fill(value, w, 8, ZImageColorspace::ZilRGB, ZImageDepth::ZilU8);
    let (animation, second, other_size) = (fill(0.0, 8), fill(200.0, 8), fill(0.0, 9));
    zil_zimg_push_frame(animation, second, 1, 4, status.0);
    zil_zimg_set_loop_count(animation, 3);
    let mut length = 0;
    let png = zil_zimg_write_to_memory(
        animation, ZImageFormat::ZilPNG, null(), &mut length, status.0,
    );
    let read = zil_zimg_new();
    zil_zimg_read_from_memory(png, length, read, status.0);
    let (mut num, mut den) = (0, 0);
    zil_zimg_frame_delay(read, 1, &mut num, &mut den, status.0);
    status.ok();
    assert_eq!((zil_zimg_frames_len(read), zil_zimg_loop_count(read)), (2, 3));
    assert_eq!((num, den), (1, 4));
    let mut frame = [0_u8; 8 * 8 * 3];
    let written =
        zil_zimg_write_frame_to_output(read, 1, frame.as_mut_ptr(), frame.len(), status.0);
    assert_eq!((written, frame[0]), (frame.len(), 200));

    zil_zimg_push_frame(animation, other_size, 1, 4, status.0);
    status.failed();
    assert_eq!(zil_zimg_frames_len(animation), 2);
    unsafe { zil_free(png.cast()) };
    for image in [animation, second, other_size, read] {
        zil_zimg_free(image);
    }
}

#[test]
fn levels_and_geometry() {
    let status = Status::new();
    let image = zil_zimg_fill(100.0, 6, 4, ZImageColorspace::ZilRGB, ZImageDepth::ZilU8);
    zil_imgproc_level(image, 0.2, 0.8, 1.0, false, status.0);
    status.ok();
    // (100 - 51) / (204 - 51) of 255
    assert_eq!(pixels(image)[0], 82);
    zil_imgproc_level(image, 0.0, 1.0, 1.0, true, status.0);
    zil_imgproc_auto_level(image, true, status.0);
    zil_imgproc_equalize(image, false, status.0);
    zil_imgproc_edge(image, 1.0, status.0);
    zil_imgproc_emboss(image, 1.0, 1.0, status.0);
    zil_imgproc_despeckle(image, status.0);
    zil_imgproc_bilateral_blur(image, 3, 3, 0.0, 0.0, status.0);
    zil_imgproc_roll(image, -1, 2, status.0);
    status.ok();
    assert_eq!(size(image), (6, 4));

    let red = [1.0_f32, 0.0, 0.0, 1.0];
    zil_imgproc_splice(image, 2, 1, 1, 0, red.as_ptr(), status.0);
    status.ok();
    assert_eq!(size(image), (8, 5));
    assert_eq!(pixels(image)[..6][3..], [255, 0, 0]);
    zil_imgproc_chop(image, 2, 1, 1, 0, status.0);
    status.ok();
    assert_eq!(size(image), (6, 4));

    zil_imgproc_chop(image, 6, 0, 0, 0, status.0);
    status.failed();
    zil_zimg_free(image);
}
