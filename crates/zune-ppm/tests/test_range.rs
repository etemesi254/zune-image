//! Samples use the full range of their type, for every kind of file
use zune_ppm::zune_core::bytestream::ZCursor;
use zune_ppm::PPMDecoder;

fn decode_u8(data: &[u8]) -> Vec<u8> {
    let pixels = PPMDecoder::new(ZCursor::new(data)).decode().unwrap();
    pixels.u8().unwrap()
}

fn decode_u16(data: &[u8]) -> Vec<u16> {
    let pixels = PPMDecoder::new(ZCursor::new(data)).decode().unwrap();
    pixels.u16().unwrap()
}

#[test]
fn max_value_becomes_white() {
    for max in [1_u16, 2, 15, 100, 127, 254, 255] {
        let raster = [0, max as u8, 255];
        let header = format!("P5\n3 1\n{max}\n");
        // samples above the maximum are white too
        assert_eq!(
            decode_u8(&[header.as_bytes(), &raster].concat()),
            [0, 255, 255]
        );
    }
    for max in [256_u16, 1023, 4095, 16383, 65534, 65535] {
        let raster = [0, max, u16::MAX].map(u16::to_be_bytes).concat();
        let header = format!("P5\n3 1\n{max}\n");
        assert_eq!(
            decode_u16(&[header.as_bytes(), &raster].concat()),
            [0, 65535, 65535]
        );
    }
    // rounded to the nearest value, 50 * 255 / 100 is 127.5
    assert_eq!(decode_u8(b"P5 3 1 100\n\x0a\x32\x5a"), [26, 128, 230]);
    let alpha = b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 2\nMAXVAL 3\nTUPLTYPE GRAYSCALE_ALPHA\nENDHDR\n\x00\x03\x01\x02";
    assert_eq!(decode_u8(alpha), [0, 255, 85, 170]);
}

#[test]
fn bitmaps_have_black_for_one() {
    let expected = [0, 255, 255, 0, 0, 255, 0, 0, 255, 255, 0, 255, 0, 255, 0, 0, 255, 0];
    // rows of 9 pixels take two bytes, the last 7 bits can be anything
    let packed = [0b1001_1011, 0b0111_1111, 0b0101_0110, 0b1000_0000];
    assert_eq!(decode_u8(&[&b"P4\n9 2\n"[..], &packed].concat()), expected);

    assert_eq!(decode_u8(b"P1\n9 2\n100110110 010101101"), expected);
    let commented = b"P1 # bits\n9 2\n1 0 0 1 1 0 1 1 0\n# second row\n01010 1101\n";
    assert_eq!(decode_u8(commented), expected);

    // in PAM files 1 is white
    let pam = b"P7\nWIDTH 2\nHEIGHT 1\nDEPTH 1\nMAXVAL 1\nTUPLTYPE BLACKANDWHITE\nENDHDR\n\x00\x01";
    assert_eq!(decode_u8(pam), [0, 255]);
}

#[test]
fn text_is_read_like_binary() {
    assert_eq!(decode_u8(b"P2\n3 1\n255\n0 17\n\n255"), [0, 17, 255]);
    assert_eq!(decode_u8(b"P2 2 1 15 # max\n5#five\n15\n"), [85, 255]);
    assert_eq!(decode_u16(b"P2\n2 1\n1023\n512 1023\n"), [32800, 65535]);
    assert_eq!(decode_u8(b"P3\n1 2\n255\n1 2 3\n4 5 999999"), [1, 2, 3, 4, 5, 255]);
}

#[test]
fn invalid_files_are_errors() {
    let files: [&[u8]; 8] = [
        b"P5\n1 1\n0\n\x01",
        b"P5\n1 1\n65536\n\x01\x01",
        b"P2\n2 1\n255\n1",
        b"P2\n2 1\n255\n1 -2",
        b"P1\n2 1\n12",
        b"P4\n9 1\n\xff",
        b"P8\n1 1\n255\n\x01",
        b"P1\n0 1\n1"
    ];
    for file in files {
        let result = PPMDecoder::new(ZCursor::new(file)).decode();
        assert!(result.is_err(), "{:?}", String::from_utf8_lossy(file));
    }
}

#[test]
fn max_value_is_known_after_the_headers() {
    let mut decoder = PPMDecoder::new(ZCursor::new(b"P5 1 1 1023\n\x00\x00"));
    assert_eq!(decoder.max_value(), None);
    decoder.decode_headers().unwrap();
    assert_eq!(decoder.max_value(), Some(1023));
}
