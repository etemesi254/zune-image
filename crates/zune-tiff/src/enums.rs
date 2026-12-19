/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! What the numbers in tags mean

macro_rules! tag_enum {
    (
        $(#[$meta:meta])* $name:ident {
            $($(#[$doc:meta])* $variant:ident = $value:literal,)*
        }
    ) => {
        $(#[$meta])*
        #[derive(Copy, Clone, Debug, Eq, PartialEq)]
        #[non_exhaustive]
        pub enum $name {
            $($(#[$doc])* $variant,)*
            /// A value this crate does not know
            Unknown(u16),
        }

        impl $name {
            /// The value as stored in a file
            pub const fn to_u16(self) -> u16 {
                match self {
                    $(Self::$variant => $value,)*
                    Self::Unknown(v) => v,
                }
            }
            pub(crate) const fn from_u16(value: u16) -> Self {
                match value {
                    $($value => Self::$variant,)*
                    v => Self::Unknown(v),
                }
            }
        }
    };
}

tag_enum! {
    /// How strips and tiles are compressed
    Compression {
        None = 1,
        /// CCITT modified Huffman, rows start on a byte
        CcittRle = 2,
        /// CCITT Group 3 fax, one or two dimensional
        Fax3 = 3,
        /// CCITT Group 4 fax
        Fax4 = 4,
        Lzw = 5,
        /// JPEG as TIFF 6.0 first described it, replaced by [`Jpeg`](Self::Jpeg)
        OldJpeg = 6,
        Jpeg = 7,
        Deflate = 8,
        /// The same data as [`CcittRle`](Self::CcittRle) with rows starting on
        /// a 16 bit word
        CcittRleW = 32771,
        PackBits = 32773,
        /// [`Deflate`](Self::Deflate) under an older number
        OldDeflate = 32946,
        // known by name only, for error messages
        NeXT = 32766,
        ThunderScan = 32809,
        SgiLog = 34676,
        SgiLog24 = 34677,
        Jpeg2000 = 34712,
        Lerc = 34887,
        Lzma = 34925,
        Zstd = 50000,
        WebP = 50001,
        JpegXl = 50002,
    }
}

tag_enum! {
    /// What the samples of a pixel mean
    Photometric {
        /// Grayscale, with 0 for white
        WhiteIsZero = 0,
        /// Grayscale, with 0 for black
        BlackIsZero = 1,
        Rgb = 2,
        /// Indices into the color map
        Palette = 3,
        /// A mask for another page of the file
        TransparencyMask = 4,
        /// Inks, usually CMYK
        Separated = 5,
        YCbCr = 6,
        CieLab = 8,
        IccLab = 9,
        ItuLab = 10,
        LogL = 32844,
        LogLuv = 32845,
        /// Sensor data with a color filter array, in DNG files
        ColorFilterArray = 32803,
        /// Demosaiced sensor data, in DNG files
        LinearRaw = 34892,
    }
}

tag_enum! {
    /// How samples were changed before compressing them
    Predictor {
        None = 1,
        /// Each sample holds the difference to the pixel on its left
        Horizontal = 2,
        /// [`Horizontal`](Self::Horizontal) on the bytes of floats, sorted by
        /// significance
        FloatingPoint = 3,
    }
}

tag_enum! {
    /// The type of a sample
    SampleFormat {
        Uint = 1,
        Int = 2,
        Float = 3,
        /// Treated as [`Uint`](Self::Uint)
        Undefined = 4,
        ComplexInt = 5,
        ComplexFloat = 6,
    }
}

/// The alpha channel of an image
#[derive(Copy, Clone, Debug, Eq, PartialEq)]
pub enum Alpha {
    /// No alpha channel
    None,
    /// The colors are multiplied by alpha (associated alpha)
    Premultiplied,
    /// The colors are not multiplied by alpha
    Straight,
}
