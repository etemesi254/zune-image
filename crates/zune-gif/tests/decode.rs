//! Decoding compared with the `gif` crate, frame by frame, on the GIFs in
//! `test-images/gif`, and edge cases.

mod common;

use common::{reference_canvases, reference_frames, test_images};
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_gif::{DisposalMethod, GifDecoder, GifDecoderErrors};

#[test]
fn indices_and_frame_info_match_the_gif_crate() {
    for path in test_images() {
        let data = std::fs::read(&path).unwrap();
        let (w, h, expected, repeat) = reference_frames(&data);
        let mut decoder = GifDecoder::new(ZCursor::new(&data));
        decoder.decode_headers().unwrap();
        assert_eq!(decoder.dimensions(), Some((w, h)), "{path:?}");
        assert_eq!(decoder.num_frames(), expected.len(), "{path:?}");
        let loops = match repeat {
            gif::Repeat::Infinite => Some(0),
            gif::Repeat::Finite(n) => Some(n)
        };
        if decoder.loop_count().is_some() || loops != Some(0) {
            assert_eq!(decoder.loop_count().unwrap_or(0), loops.unwrap(), "{path:?}");
        }
        let mut n = 0;
        while decoder.more_frames() {
            decoder.decode_headers().unwrap();
            let info = decoder.frame_info().unwrap();
            let r = &expected[n];
            assert_eq!((info.left, info.top, info.width, info.height), (r.left, r.top, r.width, r.height));
            assert_eq!(info.delay, r.delay, "{path:?} frame {n}");
            // the gif crate reports Keep for frames without a graphic control
            // extension, which mean the same as Unspecified
            let disposal = match info.disposal {
                DisposalMethod::Unspecified => 1,
                d => d.to_u8()
            };
            assert_eq!(disposal, r.disposal.max(1), "{path:?} frame {n}");
            assert_eq!(info.transparent_index, r.transparent, "{path:?} frame {n}");
            let palette: Vec<[u8; 3]> = decoder.frame_palette().iter().map(|c| [c[0], c[1], c[2]]).collect();
            assert_eq!(palette, r.palette, "{path:?} frame {n}");
            assert!(decoder.decode_indices().unwrap() == r.indices, "{path:?} frame {n}");
            n += 1;
        }
        assert_eq!(n, expected.len(), "{path:?}");
    }
}

#[test]
fn canvases_match_reference_compositing() {
    for path in test_images() {
        let data = std::fs::read(&path).unwrap();
        let (w, h, frames, _) = reference_frames(&data);
        let expected = reference_canvases(w, h, &frames);

        let mut decoder = GifDecoder::new(ZCursor::new(&data));
        decoder.decode_headers().unwrap();
        let colorspace = decoder.colorspace();
        let components = colorspace.num_components();
        let mut canvas = vec![0; decoder.output_buffer_size().unwrap()];
        let mut n = 0;
        while decoder.more_frames() {
            decoder.decode_into(&mut canvas).unwrap();
            let reference = &expected[n];
            if colorspace == ColorSpace::RGB {
                // an RGB canvas means nothing is transparent
                assert!(reference.chunks_exact(4).all(|p| p[3] == 255), "{path:?} frame {n}");
            }
            let same = canvas
                .chunks_exact(components)
                .zip(reference.chunks_exact(4))
                .all(|(a, b)| a == &b[..components]);
            assert!(same, "{path:?} frame {n} differs");
            n += 1;
        }
        assert_eq!(n, frames.len());
    }
}

#[test]
fn decode_matches_decode_into() {
    let path = test_images().into_iter().find(|p| p.ends_with("anim_restore_96x96_24f.gif")).unwrap();
    let data = std::fs::read(path).unwrap();
    let mut a = GifDecoder::new(ZCursor::new(&data));
    let mut b = GifDecoder::new(ZCursor::new(&data));
    b.decode_headers().unwrap();
    let mut canvas = vec![0; b.output_buffer_size().unwrap()];
    while b.more_frames() {
        b.decode_into(&mut canvas).unwrap();
        assert_eq!(a.decode().unwrap(), canvas);
    }
    assert!(!a.more_frames());
}

#[test]
fn colorspace_and_loop_counts() {
    let expect = [
        // later frames have a transparent color, but the first covers the canvas
        ("anim_pan_200x120_30f.gif", ColorSpace::RGB, Some(1)),
        ("anim_restore_96x96_24f.gif", ColorSpace::RGBA, Some(0)),
        ("anim_tiny_64x64_120f.gif", ColorSpace::RGBA, Some(4)),
        ("photo_dither_640x457.gif", ColorSpace::RGB, None),
        ("transparent_still_120x80.gif", ColorSpace::RGBA, None)
    ];
    for (name, colorspace, plays) in expect {
        let path = test_images().into_iter().find(|p| p.ends_with(name)).unwrap();
        let data = std::fs::read(path).unwrap();
        let mut decoder = GifDecoder::new(ZCursor::new(&data));
        decoder.decode_headers().unwrap();
        assert_eq!(decoder.colorspace(), colorspace, "{name}");
        assert_eq!(decoder.num_plays(), plays, "{name}");
    }
}

#[test]
fn truncated_files_keep_what_decoded() {
    let path = test_images().into_iter().find(|p| p.ends_with("anim_sprite_240x240_60f.gif")).unwrap();
    let data = std::fs::read(path).unwrap();
    // the header and global palette end at byte 397; data cut before that
    // cannot be decoded at all
    let mut short = GifDecoder::new(ZCursor::new(&data[..100]));
    assert!(short.decode_headers().is_err());
    for cut in [800, 2000, data.len() / 3, data.len() / 2, data.len() - 1] {
        let part = &data[..cut];
        let mut decoder = GifDecoder::new(ZCursor::new(part));
        decoder.decode_headers().unwrap();
        let mut canvas = vec![0; decoder.output_buffer_size().unwrap()];
        let mut frames = 0;
        while decoder.more_frames() {
            decoder.decode_headers().unwrap();
            if decoder.frame_info().is_none() {
                break;
            }
            decoder.decode_into(&mut canvas).unwrap();
            frames += 1;
        }
        assert!(frames <= 60);

        // strict mode reports the damage
        let strict = DecoderOptions::default().set_strict_mode(true);
        let mut decoder = GifDecoder::new_with_options(ZCursor::new(part), strict);
        let mut failed = decoder.decode_headers().is_err();
        if !failed {
            let mut canvas = vec![0; decoder.output_buffer_size().unwrap()];
            while decoder.more_frames() && !failed {
                failed = decoder.decode_into(&mut canvas).is_err();
            }
            failed |= decoder.decode_headers().is_err();
        }
        assert!(failed, "cut at {cut} not reported in strict mode");
    }
}

#[test]
fn rejects_non_gifs_and_bad_dimensions() {
    let mut d = GifDecoder::new(ZCursor::new(b"\x89PNG\r\n\x1a\n"));
    assert!(matches!(d.decode_headers(), Err(GifDecoderErrors::NotAGif)));
    let mut zero = b"GIF89a".to_vec();
    zero.extend_from_slice(&[0, 0, 5, 0, 0, 0, 0, 0x3B]);
    let mut d = GifDecoder::new(ZCursor::new(&zero));
    assert!(matches!(d.decode_headers(), Err(GifDecoderErrors::ZeroDimensions)));
    let mut big = b"GIF89a".to_vec();
    big.extend_from_slice(&[0xFF, 0xFF, 1, 0, 0, 0, 0, 0x3B]);
    let options = DecoderOptions::default().set_max_width(1000);
    let mut d = GifDecoder::new_with_options(ZCursor::new(&big), options);
    assert!(matches!(d.decode_headers(), Err(GifDecoderErrors::TooLargeDimensions(..))));
}

/// A 4x4 canvas with a 3x3 frame at (2, 2): the part outside is clipped, the
/// uncovered pixels stay transparent
#[test]
fn frames_past_the_canvas_are_clipped() {
    let mut gif = b"GIF89a".to_vec();
    gif.extend_from_slice(&[4, 0, 4, 0, 0x80, 0, 0]); // global table of 2 colors
    gif.extend_from_slice(&[255, 0, 0, 0, 0, 255]);
    gif.extend_from_slice(&[0x2C, 2, 0, 2, 0, 3, 0, 3, 0, 0]);
    // 9 pixels of index 1 as single codes: clear, nine 1s, end. Codes start
    // at 3 bits and widen to 4 once the dictionary reaches 8 entries.
    let codes = [(4_u32, 3), (1, 3), (1, 3), (1, 3), (1, 4), (1, 4), (1, 4), (1, 4), (1, 4), (1, 4), (5, 4)];
    let mut bits = 0_u64;
    let mut n = 0;
    let mut bytes = Vec::new();
    for (c, width) in codes {
        bits |= u64::from(c) << n;
        n += width;
        while n >= 8 {
            bytes.push(bits as u8);
            bits >>= 8;
            n -= 8;
        }
    }
    if n > 0 {
        bytes.push(bits as u8);
    }
    gif.push(2);
    gif.push(bytes.len() as u8);
    gif.extend_from_slice(&bytes);
    gif.extend_from_slice(&[0, 0x3B]);

    let mut decoder = GifDecoder::new(ZCursor::new(&gif));
    decoder.decode_headers().unwrap();
    assert_eq!(decoder.colorspace(), ColorSpace::RGBA);
    let canvas = decoder.decode().unwrap();
    for y in 0..4 {
        for x in 0..4 {
            let p = &canvas[(y * 4 + x) * 4..][..4];
            if x >= 2 && y >= 2 {
                assert_eq!(p, [0, 0, 255, 255]);
            } else {
                assert_eq!(p, [0, 0, 0, 0]);
            }
        }
    }
    assert_eq!(decoder.frame_info(), None);
    assert!(!decoder.more_frames());
    let _ = DisposalMethod::default();
}

/// Every frame's canvas, from any reader
fn decode_all<T: zune_core::bytestream::ZByteReaderTrait>(mut decoder: GifDecoder<T>) -> Vec<Vec<u8>> {
    decoder.decode_headers().unwrap();
    let mut canvas = vec![0; decoder.output_buffer_size().unwrap()];
    let mut frames = Vec::new();
    while decoder.more_frames() {
        decoder.decode_into(&mut canvas).unwrap();
        frames.push(canvas.clone());
    }
    frames
}

/// Readers like files can return fewer bytes than asked for before the end.
/// A small buffer forces that everywhere; even strict mode must decode the
/// same frames as from memory.
#[test]
fn short_reads_decode_the_same() {
    for path in test_images() {
        let data = std::fs::read(&path).unwrap();
        let strict = DecoderOptions::default().set_strict_mode(true);
        let reader = std::io::BufReader::with_capacity(13, std::io::Cursor::new(data.clone()));
        let from_reader = decode_all(GifDecoder::new_with_options(reader, strict));
        let from_memory = decode_all(GifDecoder::new_with_options(ZCursor::new(data.as_slice()), strict));
        assert!(from_reader == from_memory, "{path:?}");
    }
}
