//! Formats without a signature are opened by their extension
#![cfg(feature = "c64")]

use zune_core::colorspace::ColorSpace;
use zune_image::codecs::ImageFormat;
use zune_image::image::Image;

/// Write `data` to a temporary file named `name` and open it
fn open(name: &str, data: &[u8]) -> Image {
    let path = std::env::temp_dir().join(format!("zune-open-by-extension-{name}"));
    std::fs::write(&path, data).unwrap();
    let image = Image::open(&path);
    std::fs::remove_file(&path).unwrap();
    image.unwrap()
}

#[test]
fn koala_painter() {
    let mut file = vec![0; 10003];
    // a white background
    file[10002] = 1;
    // the content alone does not say what it is
    assert!(ImageFormat::guess_format(zune_core::bytestream::ZCursor::new(&file)).is_none());

    let image = open("picture.KOA", &file);
    assert_eq!(image.metadata().image_format(), Some(ImageFormat::C64));
    assert_eq!(image.dimensions(), (320, 200));
    assert_eq!(image.colorspace(), ColorSpace::RGB);
    assert!(image.flatten_to_u8()[0].iter().all(|&sample| sample == 255));
}
