use std::fs;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

#[test]
fn scan_that_ends_before_the_dnl_is_an_error_in_lenient_mode() {
    // A grey baseline JPEG, one pixel wide, restart interval of one block, DNL of 17 rows.
    let jpeg = |entropy: &[u8]| {
        let mut data = vec![0xFF, 0xD8, 0xFF, 0xDB, 0x00, 0x43, 0x00];
        data.extend([1; 64]);
        // Frame header: height 0, width 1, one component.
        data.extend([0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x00, 0x00, 0x01]);
        data.extend([0x01, 0x01, 0x11, 0x00]);
        // Two tables with the single code `0`: DC category 0, and AC end of block.
        for class_and_id in [0x00, 0x10] {
            data.extend([0xFF, 0xC4, 0x00, 0x14, class_and_id, 1]);
            data.extend([0; 16]);
        }
        data.extend([0xFF, 0xDD, 0x00, 0x04, 0x00, 0x01]);
        data.extend([0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00]);
        data.extend(entropy);
        data.extend([0xFF, 0xDC, 0x00, 0x04, 0x00, 0x11, 0xFF, 0xD9]);
        data
    };
    // Three flat blocks (two zero bits each, padded with ones) separated by RST0 and RST1.
    let intact = jpeg(&[0x3F, 0xFF, 0xD0, 0x3F, 0xFF, 0xD1, 0x3F]);
    // The same with RST1 written twice.
    let duplicated = jpeg(&[0x3F, 0xFF, 0xD0, 0x3F, 0xFF, 0xD1, 0xFF, 0xD1, 0x3F]);

    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::Luma)
        .set_strict_mode(false);
    let mut decoder = JpegDecoder::new_with_options(ZCursor::new(&intact[..]), options);
    assert_eq!(decoder.decode().unwrap(), vec![128; 17]);

    // The intact file ending before its DNL segment.
    let cut = &intact[..intact.len() - 8];
    for (name, damaged) in [
        ("RST1 written twice", &duplicated[..]),
        ("end of file before the DNL", cut),
    ] {
        let mut decoder = JpegDecoder::new_with_options(ZCursor::new(damaged), options);
        let result = decoder.decode();
        assert!(
            result.is_err(),
            "{name}: decoded {} bytes with height {}",
            result.unwrap().len(),
            decoder.info().unwrap().height
        );
    }
}

#[test]
fn test_dnl_decoding() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/images/dnl_image.jpg");
    let bytes = fs::read(path).unwrap();
    let mut decoder = JpegDecoder::new(ZCursor::new(&bytes[..]));

    // After decode_headers(), height is 0 for DNL images because the actual
    // number of lines is not known until the entropy data has been decoded.
    // Width is always available from the SOF header.
    decoder.decode_headers().unwrap();
    let info = decoder.info().unwrap();
    assert_eq!(info.width, 8192);
    assert_eq!(info.height, 0, "DNL image: height must be 0 after decode_headers (real height is in the DNL marker)");

    // decode() runs entropy decoding, intercepts the DNL marker, and returns
    // the correctly-sized pixel buffer.
    let pixels = decoder.decode().unwrap();
    let info_after = decoder.info().unwrap();
    assert_eq!(info_after.height, 7524, "DNL image: height must be set after decode()");
    assert_eq!(pixels.len(), 8192 * 7524 * 3);
    drop(pixels);

    // DNL completes the scan even though the decoder's sentinel row bound has
    // not been reached. Trailing metadata therefore has final-scan semantics:
    // it is not subject to the inter-scan marker cap, and lenient EOF is valid.
    let eoi = bytes.windows(2).rposition(|marker| marker == [0xFF, 0xD9]).unwrap();
    let mut trailing_metadata = bytes[..eoi].to_vec();
    for _ in 0..66 {
        trailing_metadata.extend([0xFF, 0xE3, 0x00, 0x02]);
    }
    let options = DecoderOptions::default().jpeg_set_out_colorspace(ColorSpace::Luma);
    let mut decoder =
        JpegDecoder::new_with_options(ZCursor::new(&trailing_metadata), options);
    let pixels = decoder.decode().unwrap();
    assert_eq!(decoder.info().unwrap().height, 7524);
    assert_eq!(pixels.len(), 8192 * 7524);
}

/// A grey baseline JPEG, one pixel wide, whose blocks are all flat: two bits of entropy data
/// each (DC difference 0, end of block). Its height is given only by a DNL after the scan.
fn dnl_flat_grey_jpeg(height: u16) -> Vec<u8> {
    let mut data = vec![0xFF, 0xD8, 0xFF, 0xDB, 0x00, 0x43, 0x00];
    data.extend([1; 64]);
    // Frame header: height 0, width 1, one component.
    data.extend([0xFF, 0xC0, 0x00, 0x0B, 0x08, 0x00, 0x00, 0x00, 0x01]);
    data.extend([0x01, 0x01, 0x11, 0x00]);
    // Two tables with the single code `0`: DC category 0, and AC end of block.
    for class_and_id in [0x00, 0x10] {
        data.extend([0xFF, 0xC4, 0x00, 0x14, class_and_id, 1]);
        data.extend([0; 16]);
    }
    data.extend([0xFF, 0xDA, 0x00, 0x08, 0x01, 0x01, 0x00, 0x00, 0x3F, 0x00]);
    // Two zero bits per block, then one bits up to the byte boundary.
    let bits = 2 * usize::from(height).div_ceil(8);
    let mut entropy = vec![0u8; bits.div_ceil(8)];
    if bits % 8 != 0 {
        *entropy.last_mut().unwrap() = 0xFF >> (bits % 8);
    }
    data.extend(entropy);
    data.extend([0xFF, 0xDC, 0x00, 0x04]);
    data.extend(height.to_be_bytes());
    data.extend([0xFF, 0xD9]);
    data
}

#[test]
fn dnl_after_a_scan_that_fits_in_the_bit_buffer() {
    for strict in [false, true] {
        let options = DecoderOptions::default()
            .jpeg_set_out_colorspace(ColorSpace::Luma)
            .set_strict_mode(strict);
        for height in [1u16, 8, 9, 96, 97, 200, 1200] {
            let data = dnl_flat_grey_jpeg(height);
            let mut decoder = JpegDecoder::new_with_options(ZCursor::new(&data[..]), options);
            let pixels = decoder
                .decode()
                .unwrap_or_else(|e| panic!("strict {strict}, height {height}: {e:?}"));
            assert_eq!(decoder.info().unwrap().height, height);
            assert_eq!(pixels, vec![128; usize::from(height)]);
        }
    }
}
