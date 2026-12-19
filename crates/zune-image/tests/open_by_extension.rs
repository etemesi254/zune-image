//! Formats without a signature are opened by their extension
#![cfg(feature = "tga")]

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
fn targa_that_the_probe_rejects() {
    // the colour map fields are set although there is no colour map, which
    // the probe takes as a sign this is not TGA
    let mut file = vec![0, 0, 3, 0, 0, 1, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 8, 0];
    file.push(42);
    assert!(ImageFormat::guess_format(zune_core::bytestream::ZCursor::new(&file)).is_none());

    let image = open("strange.tga", &file);
    assert_eq!(image.metadata().image_format(), Some(ImageFormat::TGA));
    assert_eq!(image.flatten_to_u8()[0], [42]);
}
