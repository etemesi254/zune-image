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

/// Reading from a file and from memory must give the same pixels: files are read
/// through a buffer, and decoders must handle reads that cross its end
#[test]
fn files_and_memory_decode_the_same() {
    use zune_core::bytestream::ZCursor;
    use zune_core::options::DecoderOptions;

    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-images");
    let mut compared = 0;
    for folder in ["bmp", "gif", "qoi", "tga", "tiff", "webp", "white"] {
        for entry in std::fs::read_dir(format!("{root}/{folder}")).unwrap() {
            let path = entry.unwrap().path();
            let Ok(data) = std::fs::read(&path) else { continue };
            let memory = Image::read(ZCursor::new(&data), DecoderOptions::default());
            let (Ok(file), Ok(memory)) = (Image::open(&path), memory) else {
                continue;
            };
            assert!(file.frames_ref() == memory.frames_ref(), "{}", path.display());
            compared += 1;
        }
    }
    assert!(compared > 20, "only {compared} files were compared");
}
