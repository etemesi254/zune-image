//! Hand-made pictures for each layout

use zune_c64::{C64Decoder, C64Format, PALETTE};
use zune_core::bytestream::ZCursor;

/// Decode `file`, returning its format and pixels
fn decode(file: &[u8]) -> (C64Format, Vec<u8>) {
    let mut decoder = C64Decoder::new(ZCursor::new(file));
    let pixels = decoder.decode().unwrap();
    (decoder.format().unwrap(), pixels)
}

/// The RGB pixel at `x`, `y`
fn pixel(pixels: &[u8], x: usize, y: usize) -> [u8; 3] {
    let start = (y * 320 + x) * 3;
    pixels[start..start + 3].try_into().unwrap()
}

#[test]
fn koala_bit_pairs_pick_their_colours() {
    let mut file = vec![0; 10003];
    // pairs 00 01 10 11 in the first row of the second cell
    file[2 + 8] = 0b00_01_10_11;
    // the second cell's screen byte: 2 in the upper nibble, 3 in the lower
    file[8002 + 1] = 0x23;
    file[9002 + 1] = 4;
    file[10002] = 5;

    let (format, pixels) = decode(&file);
    assert_eq!(format, C64Format::Koala);
    for (pair, color) in [5, 2, 3, 4].into_iter().enumerate() {
        // each multicolor pixel is two pixels wide
        let x = 8 + pair * 2;
        assert_eq!(pixel(&pixels, x, 0), PALETTE[color]);
        assert_eq!(pixel(&pixels, x + 1, 0), PALETTE[color]);
    }
    // the second row of that cell is background
    assert_eq!(pixel(&pixels, 8, 1), PALETTE[5]);
}

#[test]
fn koala_without_load_address() {
    let mut file = vec![0; 10001];
    file[10000] = 7;
    let (format, pixels) = decode(&file);
    assert_eq!(format, C64Format::Koala);
    assert_eq!(pixel(&pixels, 319, 199), PALETTE[7]);
}

#[test]
fn advanced_art_studio_keeps_background_before_colour_ram() {
    let mut file = vec![0; 10018];
    // the last row of the last cell: background, then colour RAM
    file[2 + 7999] = 0b00_11_00_11;
    file[9003] = 1;
    file[9018 + 999] = 2;

    let (format, pixels) = decode(&file);
    assert_eq!(format, C64Format::AdvancedArtStudio);
    assert_eq!(pixel(&pixels, 312, 199), PALETTE[1]);
    assert_eq!(pixel(&pixels, 314, 199), PALETTE[2]);
}

#[test]
fn hires_bits_take_the_upper_nibble() {
    let mut file = vec![0; 9009];
    // the first row of the cell in row 1, column 0
    file[2 + 40 * 8] = 0b1000_0001;
    file[8002 + 40] = 0x6E;

    let (format, pixels) = decode(&file);
    assert_eq!(format, C64Format::ArtStudio);
    assert_eq!(pixel(&pixels, 0, 8), PALETTE[6]);
    assert_eq!(pixel(&pixels, 1, 8), PALETTE[14]);
    assert_eq!(pixel(&pixels, 7, 8), PALETTE[6]);
}

#[test]
fn doodle_puts_the_screen_first() {
    let mut file = vec![0; 9218];
    file[2] = 0x10;
    file[1026] = 0xFF;

    let (format, pixels) = decode(&file);
    assert_eq!(format, C64Format::Doodle);
    assert_eq!(pixel(&pixels, 0, 0), PALETTE[1]);
    assert_eq!(pixel(&pixels, 0, 1), PALETTE[0]);
}

#[test]
fn other_lengths_are_an_error() {
    for length in [0, 2, 9000, 10002, 10019, 100_000] {
        let file = vec![0; length];
        assert!(
            C64Decoder::new(ZCursor::new(&file)).decode().is_err(),
            "{length}"
        );
    }
}
