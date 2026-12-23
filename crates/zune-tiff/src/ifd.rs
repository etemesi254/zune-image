/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! The container: the file header, directories (IFDs) and tag values

use alloc::string::String;
use alloc::vec::Vec;

use zune_core::bit_depth::ByteEndian;
use zune_core::bytestream::{ZByteReaderTrait, ZReader, ZSeekFrom};
use zune_core::log::warn;

use crate::errors::TiffDecoderErrors;

/// Version number of a TIFF with 32 bit offsets
pub(crate) const CLASSIC_VERSION: u16 = 42;
/// Version number of a BigTIFF, with 64 bit offsets
pub(crate) const BIG_VERSION: u16 = 43;

/// Most bytes read at once, so that a corrupt length cannot make us allocate
/// much more than the file holds
const READ_STEP: usize = 1 << 20;

/// The value of a tag.
///
/// [`to_u64s`](Self::to_u64s) and [`to_f64s`](Self::to_f64s) read numbers
/// without caring how they are stored, which differs between writers.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub enum TagValue {
    /// Unsigned 8 bit integers
    Byte(Vec<u8>),
    /// Text. Bytes that are not UTF-8 are replaced
    Ascii(String),
    /// Unsigned 16 bit integers
    Short(Vec<u16>),
    /// Unsigned 32 bit integers, also used for directory offsets
    Long(Vec<u32>),
    /// Fractions, as numerator and denominator
    Rational(Vec<(u32, u32)>),
    /// Signed 8 bit integers
    SByte(Vec<i8>),
    /// Bytes whose meaning depends on the tag
    Undefined(Vec<u8>),
    /// Signed 16 bit integers
    SShort(Vec<i16>),
    /// Signed 32 bit integers
    SLong(Vec<i32>),
    /// Signed fractions, as numerator and denominator
    SRational(Vec<(i32, i32)>),
    /// 32 bit floats
    Float(Vec<f32>),
    /// 64 bit floats
    Double(Vec<f64>),
    /// Unsigned 64 bit integers, also used for directory offsets (BigTIFF)
    Long8(Vec<u64>),
    /// Signed 64 bit integers (BigTIFF)
    SLong8(Vec<i64>),
}

impl TagValue {
    /// The values as unsigned integers. `None` for text, fractions, floats and
    /// if any is negative
    pub fn to_u64s(&self) -> Option<Vec<u64>> {
        fn signed<T: Copy>(v: &[T]) -> Option<Vec<u64>>
        where
            u64: TryFrom<T>,
        {
            v.iter().map(|&x| u64::try_from(x).ok()).collect()
        }
        match self {
            TagValue::Byte(v) | TagValue::Undefined(v) => {
                Some(v.iter().map(|&x| u64::from(x)).collect())
            }
            TagValue::Short(v) => Some(v.iter().map(|&x| u64::from(x)).collect()),
            TagValue::Long(v) => Some(v.iter().map(|&x| u64::from(x)).collect()),
            TagValue::Long8(v) => Some(v.clone()),
            TagValue::SByte(v) => signed(v),
            TagValue::SShort(v) => signed(v),
            TagValue::SLong(v) => signed(v),
            TagValue::SLong8(v) => signed(v),
            _ => None,
        }
    }

    /// The values as floats. `None` for text
    #[allow(clippy::cast_precision_loss)]
    pub fn to_f64s(&self) -> Option<Vec<f64>> {
        Some(match self {
            TagValue::Ascii(_) => return None,
            TagValue::Byte(v) | TagValue::Undefined(v) => v.iter().map(|&x| f64::from(x)).collect(),
            TagValue::Short(v) => v.iter().map(|&x| f64::from(x)).collect(),
            TagValue::Long(v) => v.iter().map(|&x| f64::from(x)).collect(),
            TagValue::Rational(v) => v
                .iter()
                .map(|&(n, d)| f64::from(n) / f64::from(d))
                .collect(),
            TagValue::SByte(v) => v.iter().map(|&x| f64::from(x)).collect(),
            TagValue::SShort(v) => v.iter().map(|&x| f64::from(x)).collect(),
            TagValue::SLong(v) => v.iter().map(|&x| f64::from(x)).collect(),
            TagValue::SRational(v) => v
                .iter()
                .map(|&(n, d)| f64::from(n) / f64::from(d))
                .collect(),
            TagValue::Float(v) => v.iter().map(|&x| f64::from(x)).collect(),
            TagValue::Double(v) => v.clone(),
            TagValue::Long8(v) => v.iter().map(|&x| x as f64).collect(),
            TagValue::SLong8(v) => v.iter().map(|&x| x as f64).collect(),
        })
    }

    /// The bytes of a [`Byte`](Self::Byte) or [`Undefined`](Self::Undefined)
    /// value
    pub fn into_bytes(self) -> Option<Vec<u8>> {
        match self {
            TagValue::Byte(v) | TagValue::Undefined(v) => Some(v),
            _ => None,
        }
    }

    /// The text of an [`Ascii`](Self::Ascii) value
    pub fn as_str(&self) -> Option<&str> {
        match self {
            TagValue::Ascii(v) => Some(v),
            _ => None,
        }
    }

    /// Parse `data`, the bytes of a value of type `kind` in `endian` order
    fn parse(kind: u16, data: Vec<u8>, endian: ByteEndian) -> Option<TagValue> {
        macro_rules! numbers {
            ($t:ty) => {
                data.chunks_exact(core::mem::size_of::<$t>())
                    .map(|c| {
                        let c = c.try_into().unwrap();
                        match endian {
                            ByteEndian::LE => <$t>::from_le_bytes(c),
                            ByteEndian::BE => <$t>::from_be_bytes(c),
                        }
                    })
                    .collect::<Vec<$t>>()
            };
        }
        fn pairs<T: Copy>(v: &[T]) -> Vec<(T, T)> {
            v.chunks_exact(2).map(|c| (c[0], c[1])).collect()
        }
        Some(match kind {
            1 => TagValue::Byte(data),
            2 => {
                let end = data.iter().rposition(|&b| b != 0).map_or(0, |i| i + 1);
                TagValue::Ascii(String::from_utf8_lossy(&data[..end]).into_owned())
            }
            3 => TagValue::Short(numbers!(u16)),
            4 | 13 => TagValue::Long(numbers!(u32)),
            5 => TagValue::Rational(pairs(&numbers!(u32))),
            6 => TagValue::SByte(numbers!(i8)),
            7 => TagValue::Undefined(data),
            8 => TagValue::SShort(numbers!(i16)),
            9 => TagValue::SLong(numbers!(i32)),
            10 => TagValue::SRational(pairs(&numbers!(i32))),
            11 => TagValue::Float(numbers!(f32)),
            12 => TagValue::Double(numbers!(f64)),
            16 | 18 => TagValue::Long8(numbers!(u64)),
            17 => TagValue::SLong8(numbers!(i64)),
            _ => return None,
        })
    }

    /// The type number, the number of values and the bytes in little endian
    /// order, for writing
    pub(crate) fn to_le_bytes(&self) -> (u16, u64, Vec<u8>) {
        macro_rules! bytes {
            ($v:expr) => {
                $v.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>()
            };
        }
        macro_rules! fractions {
            ($v:expr) => {
                $v.iter()
                    .flat_map(|(n, d)| [n.to_le_bytes(), d.to_le_bytes()])
                    .flatten()
                    .collect::<Vec<u8>>()
            };
        }
        let (kind, count, data) = match self {
            TagValue::Byte(v) => (1, v.len(), v.clone()),
            TagValue::Ascii(v) => {
                let mut data = v.as_bytes().to_vec();
                data.push(0);
                (2, data.len(), data)
            }
            TagValue::Short(v) => (3, v.len(), bytes!(v)),
            TagValue::Long(v) => (4, v.len(), bytes!(v)),
            TagValue::Rational(v) => (5, v.len(), fractions!(v)),
            TagValue::SByte(v) => (6, v.len(), bytes!(v)),
            TagValue::Undefined(v) => (7, v.len(), v.clone()),
            TagValue::SShort(v) => (8, v.len(), bytes!(v)),
            TagValue::SLong(v) => (9, v.len(), bytes!(v)),
            TagValue::SRational(v) => (10, v.len(), fractions!(v)),
            TagValue::Float(v) => (11, v.len(), bytes!(v)),
            TagValue::Double(v) => (12, v.len(), bytes!(v)),
            TagValue::Long8(v) => (16, v.len(), bytes!(v)),
            TagValue::SLong8(v) => (17, v.len(), bytes!(v)),
        };
        (kind, count as u64, data)
    }
}

/// Bytes a value of type `kind` takes, 0 for unknown types
const fn type_size(kind: u16) -> u64 {
    match kind {
        1 | 2 | 6 | 7 => 1,
        3 | 8 => 2,
        4 | 9 | 11 | 13 => 4,
        5 | 10 | 12 | 16 | 17 | 18 => 8,
        _ => 0,
    }
}

/// One entry of a directory. The value is read when asked for
#[derive(Copy, Clone, Debug)]
pub(crate) struct Entry {
    pub tag: u16,
    kind: u16,
    count: u64,
    /// The value if it fits, else its offset, as stored
    inline: [u8; 8],
}

/// A directory: the tags of one page
#[derive(Clone, Debug, Default)]
pub(crate) struct Directory {
    pub entries: Vec<Entry>,
}

impl Directory {
    /// The first entry for `tag`. Files with duplicates exist, and libtiff
    /// uses the first one too
    pub fn get(&self, tag: u16) -> Option<Entry> {
        self.entries.iter().find(|e| e.tag == tag).copied()
    }
}

/// Reads directories and values from the file
pub(crate) struct Container<T: ZByteReaderTrait> {
    stream: ZReader<T>,
    pub endian: ByteEndian,
    /// 64 bit offsets
    pub big: bool,
}

impl<T: ZByteReaderTrait> Container<T> {
    pub fn new(source: T) -> Container<T> {
        Container {
            stream: ZReader::new(source),
            endian: ByteEndian::LE,
            big: false,
        }
    }

    pub fn into_inner(self) -> T {
        self.stream.consume()
    }

    /// Move to `offset`. Offsets no file can have are refused, adding to them
    /// could overflow in readers
    fn seek(&mut self, offset: u64) -> Result<(), TiffDecoderErrors> {
        if offset > i64::MAX as u64 / 2 {
            return Err(TiffDecoderErrors::Static(
                "An offset is outside of the file",
            ));
        }
        self.stream.seek(ZSeekFrom::Start(offset))?;
        Ok(())
    }

    fn u16(&mut self) -> Result<u16, TiffDecoderErrors> {
        Ok(match self.endian {
            ByteEndian::LE => self.stream.get_u16_le_err()?,
            ByteEndian::BE => self.stream.get_u16_be_err()?,
        })
    }

    fn u32(&mut self) -> Result<u32, TiffDecoderErrors> {
        Ok(match self.endian {
            ByteEndian::LE => self.stream.get_u32_le_err()?,
            ByteEndian::BE => self.stream.get_u32_be_err()?,
        })
    }

    fn u64(&mut self) -> Result<u64, TiffDecoderErrors> {
        Ok(match self.endian {
            ByteEndian::LE => self.stream.get_u64_le_err()?,
            ByteEndian::BE => self.stream.get_u64_be_err()?,
        })
    }

    fn offset(&mut self) -> Result<u64, TiffDecoderErrors> {
        if self.big {
            self.u64()
        } else {
            self.u32().map(u64::from)
        }
    }

    /// Read the file header. Returns the offset of the first directory
    pub fn read_header(&mut self) -> Result<u64, TiffDecoderErrors> {
        let magic = self
            .stream
            .read_fixed_bytes_or_error::<2>()
            .map_err(|_| TiffDecoderErrors::NotATiff)?;
        self.endian = match &magic {
            b"II" => ByteEndian::LE,
            b"MM" => ByteEndian::BE,
            _ => return Err(TiffDecoderErrors::NotATiff),
        };
        match self.u16()? {
            CLASSIC_VERSION => self.big = false,
            BIG_VERSION => {
                self.big = true;
                // offset size, always 8, and a constant 0
                if self.u16()? != 8 || self.u16()? != 0 {
                    return Err(TiffDecoderErrors::NotATiff);
                }
            }
            _ => return Err(TiffDecoderErrors::NotATiff),
        }
        self.offset()
    }

    /// Number of entries of the directory at `offset`
    fn entry_count(&mut self, offset: u64) -> Result<u64, TiffDecoderErrors> {
        self.seek(offset)?;
        if self.big {
            self.u64()
        } else {
            self.u16().map(u64::from)
        }
    }

    /// The offset of the directory after the one at `offset`, 0 for none
    pub fn next_directory(&mut self, offset: u64) -> Result<u64, TiffDecoderErrors> {
        let count = self.entry_count(offset)?;
        let (count_size, entry_size) = if self.big { (8, 20) } else { (2, 12) };
        let end = count
            .checked_mul(entry_size)
            .and_then(|size| size.checked_add(offset + count_size))
            .ok_or(TiffDecoderErrors::OverflowError("directory size"))?;
        self.seek(end)?;
        self.offset()
    }

    /// Read the directory at `offset`. If the file ends inside of it, the
    /// entries before that are kept
    pub fn read_directory(&mut self, offset: u64) -> Result<Directory, TiffDecoderErrors> {
        let count = self.entry_count(offset)?;
        let mut entries = Vec::new();
        // tags are 16 bit numbers, there is no use for more
        for _ in 0..count.min(u64::from(u16::MAX) + 1) {
            match self.read_entry() {
                Ok(entry) => entries.push(entry),
                Err(_) => {
                    warn!("Directory at {offset} is cut short");
                    break;
                }
            }
        }
        Ok(Directory { entries })
    }

    fn read_entry(&mut self) -> Result<Entry, TiffDecoderErrors> {
        let tag = self.u16()?;
        let kind = self.u16()?;
        let mut inline = [0; 8];
        let count = if self.big {
            let count = self.u64()?;
            self.stream.read_exact_bytes(&mut inline)?;
            count
        } else {
            let count = u64::from(self.u32()?);
            self.stream.read_exact_bytes(&mut inline[..4])?;
            count
        };
        Ok(Entry {
            tag,
            kind,
            count,
            inline,
        })
    }

    /// Read the value of an entry. `None` if its type is unknown
    pub fn read_value(&mut self, entry: &Entry) -> Result<Option<TagValue>, TiffDecoderErrors> {
        let size = type_size(entry.kind);
        if size == 0 {
            return Ok(None);
        }
        let length = entry
            .count
            .checked_mul(size)
            .ok_or(TiffDecoderErrors::OverflowError("tag size"))?;
        let data = if length <= if self.big { 8 } else { 4 } {
            entry.inline[..length as usize].to_vec()
        } else {
            let i = entry.inline;
            let offset = match (self.big, self.endian) {
                (true, ByteEndian::LE) => u64::from_le_bytes(i),
                (true, ByteEndian::BE) => u64::from_be_bytes(i),
                (false, ByteEndian::LE) => u64::from(u32::from_le_bytes([i[0], i[1], i[2], i[3]])),
                (false, ByteEndian::BE) => u64::from(u32::from_be_bytes([i[0], i[1], i[2], i[3]])),
            };
            let mut data = Vec::new();
            self.read_at(offset, length, &mut data)?;
            if data.len() as u64 != length {
                return Err(TiffDecoderErrors::InvalidTag(
                    entry.tag,
                    "the value is outside of the file",
                ));
            }
            data
        };
        Ok(TagValue::parse(entry.kind, data, self.endian))
    }

    /// Fill `out` with the bytes at `offset`. Returns how many there are before
    /// the end of the file
    pub fn read_into(&mut self, offset: u64, out: &mut [u8]) -> Result<usize, TiffDecoderErrors> {
        if self.seek(offset).is_err() {
            return Ok(0);
        }
        self.read_next(out)
    }

    /// [`read_into`](Self::read_into) from where the last read ended
    pub fn read_next(&mut self, out: &mut [u8]) -> Result<usize, TiffDecoderErrors> {
        let mut end = 0;
        // one read can return less than asked for before the end
        while end < out.len() {
            match self.stream.read_bytes(&mut out[end..])? {
                0 => break,
                read => end += read,
            }
        }
        Ok(end)
    }

    /// Read up to `length` bytes at `offset` into `out`, replacing what is in
    /// it. `out` is shorter if the file ends before that.
    pub fn read_at(
        &mut self, offset: u64, length: u64, out: &mut Vec<u8>,
    ) -> Result<(), TiffDecoderErrors> {
        out.clear();
        let mut left = usize::try_from(length).unwrap_or(usize::MAX);
        let mut offset = offset;
        while left > 0 {
            let start = out.len();
            let step = left.min(READ_STEP);
            out.resize(start + step, 0);
            let read = self.read_into(offset, &mut out[start..])?;
            out.truncate(start + read);
            if read < step {
                break;
            }
            left -= step;
            offset += step as u64;
        }
        Ok(())
    }
}
