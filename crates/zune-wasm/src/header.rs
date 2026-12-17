/*
 * Copyright (c) 2026.
 *
 * This software is free software;
 *
 * You can redistribute it or modify it under terms of the MIT, Apache License or Zlib license
 */

//! Facts `metadata()` reports that the decoders do not: read straight from
//! the JPEG, PNG and GIF headers.

/// Header facts; anything not found stays `None`
#[derive(Default, Debug)]
pub struct HeaderInfo {
    pub is_progressive: Option<bool>,
    pub is_palette: Option<bool>,
    pub bits_per_sample: Option<u32>,
    pub chroma_subsampling: Option<String>,
    pub density: Option<f64>,
    pub resolution_unit: Option<&'static str>,
    pub background: Option<[u16; 3]>,
    pub exif: Option<Vec<u8>>,
    pub xmp: Option<Vec<u8>>,
    /// GIF: the first frame's delay in milliseconds (0 without a GCE)
    pub first_delay_ms: Option<u32>,
}

fn be16(d: &[u8], i: usize) -> Option<usize> {
    Some(usize::from(u16::from_be_bytes([
        *d.get(i)?,
        *d.get(i + 1)?,
    ])))
}

fn be32(d: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_be_bytes(d.get(i..i + 4)?.try_into().ok()?))
}

const XMP_JPEG: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";

/// Read what the header says, by the file's signature
pub fn read(data: &[u8]) -> HeaderInfo {
    if data.starts_with(&[0xFF, 0xD8]) {
        jpeg(data)
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(data)
    } else if data.starts_with(b"GIF8") {
        gif(data)
    } else {
        None
    }
    .unwrap_or_default()
}

fn jpeg(d: &[u8]) -> Option<HeaderInfo> {
    let mut info = HeaderInfo {
        is_palette: Some(false),
        // libjpeg's default when there is no JFIF density
        density: Some(72.0),
        resolution_unit: Some("inch"),
        ..HeaderInfo::default()
    };
    let mut i = 2;
    while i + 4 <= d.len() {
        if d[i] != 0xFF {
            break;
        }
        let marker = d[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        let len = be16(d, i + 2)?;
        let body = d.get(i + 4..i + 2 + len)?;
        match marker {
            0xE0 if body.starts_with(b"JFIF\0") && body.len() >= 12 => {
                let (units, x) = (body[7], be16(body, 8)? as f64);
                match units {
                    1 => info.density = Some(x),
                    2 => {
                        info.density = Some((x * 2.54).round());
                        info.resolution_unit = Some("cm");
                    }
                    _ => {}
                }
            }
            0xE1 if body.starts_with(b"Exif\0\0") => info.exif = Some(body.to_vec()),
            0xE1 if body.starts_with(XMP_JPEG) => info.xmp = Some(body[XMP_JPEG.len()..].to_vec()),
            0xC0..=0xCF if !matches!(marker, 0xC4 | 0xC8 | 0xCC) => {
                info.is_progressive = Some(matches!(marker, 0xC2 | 0xC6 | 0xCA | 0xCE));
                let components = usize::from(*body.get(5)?);
                let factors = *body.get(7)?;
                let (h, v) = (factors >> 4, factors & 15);
                let mut chroma = match (h, v) {
                    (1, 1) => "4:4:4",
                    (2, 1) => "4:2:2",
                    (2, 2) => "4:2:0",
                    (1, 2) => "4:4:0",
                    (4, 1) => "4:1:1",
                    (4, 2) => "4:1:0",
                    _ => "4:4:4",
                }
                .to_string();
                if components == 4 {
                    chroma.push_str(":4");
                }
                if components >= 3 {
                    info.chroma_subsampling = Some(chroma);
                }
                break;
            }
            0xDA => break,
            _ => {}
        }
        i += 2 + len;
    }
    Some(info)
}

fn png(d: &[u8]) -> Option<HeaderInfo> {
    let mut info = HeaderInfo {
        density: Some(72.0),
        ..HeaderInfo::default()
    };
    let mut depth = 8;
    let mut i = 8;
    while i + 8 <= d.len() {
        let len = be32(d, i)? as usize;
        let kind = d.get(i + 4..i + 8)?;
        let body = d.get(i + 8..i + 8 + len)?;
        match kind {
            b"IHDR" => {
                depth = u32::from(*body.get(8)?);
                info.bits_per_sample = Some(depth);
                info.is_palette = Some(*body.get(9)? == 3);
                info.is_progressive = Some(*body.get(12)? == 1);
            }
            b"pHYs" if body.len() >= 9 && body[8] == 1 => {
                info.density = Some((f64::from(be32(body, 0)?) * 0.0254).round());
            }
            b"bKGD" if body.len() >= 6 => {
                // 16-bit samples, scaled to 8-bit as sharp reports them
                let v =
                    |k: usize| be16(body, k).map(|x| if depth == 16 { x >> 8 } else { x } as u16);
                info.background = Some([v(0)?, v(2)?, v(4)?]);
            }
            b"bKGD" if body.len() == 2 => {
                let g = be16(body, 0)? as u16;
                let g = if depth == 16 { g >> 8 } else { g };
                info.background = Some([g, g, g]);
            }
            b"eXIf" => info.exif = Some(body.to_vec()),
            b"iTXt" if body.starts_with(b"XML:com.adobe.xmp\0") => {
                // keyword, NUL, compression flag and method, language and
                // translated keyword (each NUL terminated), then the text
                let mut rest = &body[b"XML:com.adobe.xmp\0".len()..];
                if rest.first() == Some(&0) && rest.len() > 2 {
                    rest = &rest[2..];
                    for _ in 0..2 {
                        let end = rest.iter().position(|&b| b == 0)?;
                        rest = &rest[end + 1..];
                    }
                    info.xmp = Some(rest.to_vec());
                }
            }
            b"IEND" => break,
            _ => {}
        }
        i += 12 + len;
    }
    Some(info)
}

fn gif(d: &[u8]) -> Option<HeaderInfo> {
    let packed = *d.get(10)?;
    let background_index = usize::from(*d.get(11)?);
    let mut info = HeaderInfo {
        is_palette: Some(true),
        bits_per_sample: Some(u32::from(packed & 7) + 1),
        first_delay_ms: Some(0),
        ..HeaderInfo::default()
    };
    let mut i = 13;
    if packed & 0x80 != 0 {
        let table = 3 << ((packed & 7) + 1);
        if let Some(rgb) = d.get(13 + 3 * background_index..16 + 3 * background_index) {
            info.background = Some([rgb[0].into(), rgb[1].into(), rgb[2].into()]);
        }
        i += table;
    }
    // skip extensions to the first image descriptor, for the interlace flag
    while let Some(&byte) = d.get(i) {
        match byte {
            0x21 => {
                // a graphic control extension carries the frame delay
                if d.get(i + 1) == Some(&0xF9) {
                    if let Some(&[lo, hi]) = d
                        .get(i + 4..i + 6)
                        .map(|b| <&[u8; 2]>::try_from(b).unwrap())
                    {
                        info.first_delay_ms = Some(u32::from(u16::from_le_bytes([lo, hi])) * 10);
                    }
                }
                i += 2;
                while let Some(&size) = d.get(i) {
                    i += 1 + usize::from(size);
                    if size == 0 {
                        break;
                    }
                }
            }
            0x2C => {
                info.is_progressive = Some(d.get(i + 9)? & 0x40 != 0);
                break;
            }
            _ => break,
        }
    }
    Some(info)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jpeg_facts() {
        let mut d = vec![0xFF, 0xD8];
        d.extend([0xFF, 0xE0, 0, 16]);
        d.extend(b"JFIF\0\x01\x01\x01\x00\x48\x00\x48\x00\x00");
        d.extend([
            0xFF, 0xC2, 0, 17, 8, 0, 16, 0, 16, 3, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1,
        ]);
        let info = read(&d);
        assert_eq!(info.is_progressive, Some(true));
        assert_eq!(info.chroma_subsampling.as_deref(), Some("4:2:0"));
        assert_eq!(info.density, Some(72.0));
    }
}
