/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Tag numbers, for [`TiffDecoder::tag`](crate::TiffDecoder::tag) and
//! [`TiffEncoder::set_tag`](crate::TiffEncoder::set_tag).
//!
//! Any number can be used, these are the ones the crate reads or writes and
//! the ones most often asked for.

macro_rules! tags {
    ($($(#[$doc:meta])* $name:ident = $value:literal;)*) => {
        $($(#[$doc])* pub const $name: u16 = $value;)*
    };
}

tags! {
    /// Bit 0: a smaller version of another page, bit 1: one page of many,
    /// bit 2: a transparency mask
    NEW_SUBFILE_TYPE = 254;
    /// The older form of [`NEW_SUBFILE_TYPE`]
    SUBFILE_TYPE = 255;
    IMAGE_WIDTH = 256;
    IMAGE_LENGTH = 257;
    BITS_PER_SAMPLE = 258;
    COMPRESSION = 259;
    PHOTOMETRIC_INTERPRETATION = 262;
    /// Whether the first pixel is in the high (1) or low (2) bits of a byte
    FILL_ORDER = 266;
    DOCUMENT_NAME = 269;
    IMAGE_DESCRIPTION = 270;
    MAKE = 271;
    MODEL = 272;
    STRIP_OFFSETS = 273;
    /// How to turn the image to display it, with the same values as in EXIF
    ORIENTATION = 274;
    SAMPLES_PER_PIXEL = 277;
    ROWS_PER_STRIP = 278;
    STRIP_BYTE_COUNTS = 279;
    X_RESOLUTION = 282;
    Y_RESOLUTION = 283;
    PLANAR_CONFIGURATION = 284;
    T4_OPTIONS = 292;
    T6_OPTIONS = 293;
    /// 1 for none, 2 for inches, 3 for centimetres
    RESOLUTION_UNIT = 296;
    PAGE_NUMBER = 297;
    SOFTWARE = 305;
    DATE_TIME = 306;
    ARTIST = 315;
    PREDICTOR = 317;
    COLOR_MAP = 320;
    TILE_WIDTH = 322;
    TILE_LENGTH = 323;
    TILE_OFFSETS = 324;
    TILE_BYTE_COUNTS = 325;
    /// Offsets of more directories that belong to this page
    SUB_IFDS = 330;
    INK_SET = 332;
    EXTRA_SAMPLES = 338;
    SAMPLE_FORMAT = 339;
    JPEG_TABLES = 347;
    JPEG_PROC = 512;
    JPEG_INTERCHANGE_FORMAT = 513;
    JPEG_INTERCHANGE_FORMAT_LENGTH = 514;
    JPEG_RESTART_INTERVAL = 515;
    JPEG_Q_TABLES = 519;
    JPEG_DC_TABLES = 520;
    JPEG_AC_TABLES = 521;
    YCBCR_COEFFICIENTS = 529;
    YCBCR_SUB_SAMPLING = 530;
    YCBCR_POSITIONING = 531;
    REFERENCE_BLACK_WHITE = 532;
    XMP = 700;
    COPYRIGHT = 33432;
    IPTC = 33723;
    EXIF_IFD = 34665;
    ICC_PROFILE = 34675;
    GPS_IFD = 34853;
    /// GeoTIFF: size of a pixel in model units
    GEO_PIXEL_SCALE = 33550;
    GEO_TIE_POINTS = 33922;
    GEO_KEY_DIRECTORY = 34735;
    /// GDAL: the sample value that means no data, as text
    GDAL_NODATA = 42113;
}
