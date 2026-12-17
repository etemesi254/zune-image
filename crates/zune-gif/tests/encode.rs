//! Encoding: GIFs decode, re-encode and decode back to the same frames, and
//! the `gif` crate reads what the encoder writes.

mod common;

use common::{reference_canvases, reference_frames, test_image, test_images};
use zune_core::bit_depth::BitDepth;
use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::EncoderOptions;
use zune_gif::{GifDecoder, GifEncoder, GifEncoderErrors};

/// Every frame's canvas and delay, the colorspace and the number of plays
struct Decoded {
    width:      usize,
    height:     usize,
    colorspace: ColorSpace,
    frames:     Vec<(Vec<u8>, u16)>,
    num_plays:  Option<u32>
}

fn decode(data: &[u8]) -> Decoded {
    let mut decoder = GifDecoder::new(ZCursor::new(data));
    decoder.decode_headers().unwrap();
    let (width, height) = decoder.dimensions().unwrap();
    let mut canvas = vec![0; decoder.output_buffer_size().unwrap()];
    let mut frames = Vec::new();
    while decoder.more_frames() {
        decoder.decode_headers().unwrap();
        let delay = decoder.frame_info().unwrap().delay;
        decoder.decode_into(&mut canvas).unwrap();
        frames.push((canvas.clone(), delay));
    }
    Decoded {
        width,
        height,
        colorspace: decoder.colorspace(),
        frames,
        num_plays: decoder.num_plays()
    }
}

fn encode(frames: &[(Vec<u8>, u16)], w: usize, h: usize, colorspace: ColorSpace, plays: Option<u32>) -> Vec<u8> {
    let options = EncoderOptions::new(w, h, colorspace, BitDepth::Eight);
    let mut encoder = GifEncoder::new(&frames[0].0, options);
    if frames.len() > 1 {
        encoder.set_animation(plays.unwrap_or(0), frames[0].1);
        for (data, delay) in &frames[1..] {
            encoder.add_frame(data, *delay);
        }
    }
    let mut out = Vec::new();
    encoder.encode(&mut out).unwrap();
    out
}

/// RGBA canvases of the `gif` crate decoding `data`, compositing as the spec says
fn reference_rgba(data: &[u8]) -> Vec<Vec<u8>> {
    let (w, h, frames, _) = reference_frames(data);
    reference_canvases(w, h, &frames)
}

fn to_rgba(canvas: &[u8], colorspace: ColorSpace) -> Vec<u8> {
    match colorspace {
        ColorSpace::RGBA => canvas.to_vec(),
        ColorSpace::RGB => canvas.chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        ColorSpace::Luma => canvas.iter().flat_map(|&v| [v, v, v, 255]).collect(),
        ColorSpace::LumaA => canvas
            .chunks_exact(2)
            .flat_map(|p| if p[1] < 128 { [0; 4] } else { [p[0], p[0], p[0], 255] })
            .collect(),
        _ => unreachable!()
    }
}

#[test]
fn test_images_round_trip_exactly() {
    for path in test_images() {
        let data = std::fs::read(&path).unwrap();
        let original = decode(&data);
        let encoded = encode(
            &original.frames,
            original.width,
            original.height,
            original.colorspace,
            original.num_plays
        );
        let again = decode(&encoded);
        assert_eq!(again.frames.len(), original.frames.len(), "{path:?}");
        assert_eq!(again.num_plays, original.num_plays, "{path:?}");
        for (i, (a, b)) in original.frames.iter().zip(&again.frames).enumerate() {
            assert_eq!(a.1, b.1, "{path:?} delay of frame {i}");
            assert!(
                to_rgba(&a.0, original.colorspace) == to_rgba(&b.0, again.colorspace),
                "{path:?} frame {i} differs"
            );
        }
        // an independent decoder agrees
        let reference = reference_rgba(&encoded);
        for (i, (a, b)) in original.frames.iter().zip(&reference).enumerate() {
            assert!(to_rgba(&a.0, original.colorspace) == *b, "{path:?} frame {i}, gif crate");
        }
        // smaller than or close to the original
        assert!(encoded.len() < data.len() * 5 / 4 + 1024, "{path:?}: {} vs {}", encoded.len(), data.len());
    }
}

#[test]
fn single_frame_round_trips_exactly() {
    let data = test_image("screen_800x450.gif");
    let original = decode(&data);
    let encoded = encode(&original.frames, 800, 450, original.colorspace, None);
    let again = decode(&encoded);
    assert_eq!(again.frames.len(), 1);
    assert_eq!(again.num_plays, None);
    assert_eq!(again.colorspace, ColorSpace::RGB);
    assert!(again.frames[0].0 == original.frames[0].0);
    // no graphic control extension or loop block for an opaque still
    assert!(!encoded.windows(2).any(|w| w == [0x21, 0xF9]));
    assert!(!encoded.windows(11).any(|w| w == b"NETSCAPE2.0"));
}

/// A gradient with far more than 256 colors is reduced to a palette, with
/// and without dithering
#[test]
fn many_colors_are_quantized() {
    let (w, h) = (256, 128);
    let pixels: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            let (x, y) = (i % w, i / w);
            [x as u8, (y * 2) as u8, ((x + y) / 2) as u8]
        })
        .collect();
    for dither in [false, true] {
        let options = EncoderOptions::new(w, h, ColorSpace::RGB, BitDepth::Eight).set_gif_dither(dither);
        let mut out = Vec::new();
        GifEncoder::new(&pixels, options).encode(&mut out).unwrap();
        let decoded = decode(&out);
        let canvas = &decoded.frames[0].0;
        let mse: f64 = canvas
            .iter()
            .zip(&pixels)
            .map(|(&a, &b)| (f64::from(a) - f64::from(b)).powi(2))
            .sum::<f64>()
            / canvas.len() as f64;
        let psnr = 10.0 * (255.0_f64 * 255.0 / mse).log10();
        assert!(psnr > 30.0, "dither {dither}: psnr {psnr}");
        assert_eq!(reference_rgba(&out)[0], to_rgba(canvas, ColorSpace::RGB));
    }
}

/// Smooth gradients with many colors each, changing everywhere: each frame
/// gets its own palette
#[test]
fn animation_with_many_colors() {
    let (w, h) = (64, 48);
    let frames: Vec<(Vec<u8>, u16)> = (0..5)
        .map(|f| {
            let data = (0..w * h)
                .flat_map(|i| {
                    let (x, y) = (i % w, i / w);
                    [(x * 4) as u8, (y * 5) as u8, ((x + y) * 2 + f * 30) as u8]
                })
                .collect();
            (data, 7)
        })
        .collect();
    let encoded = encode(&frames, w, h, ColorSpace::RGB, Some(2));
    let decoded = decode(&encoded);
    assert_eq!(decoded.frames.len(), 5);
    assert_eq!(decoded.num_plays, Some(2));
    let reference = reference_rgba(&encoded);
    for (i, ((canvas, delay), (source, _))) in decoded.frames.iter().zip(&frames).enumerate() {
        assert_eq!(*delay, 7);
        assert_eq!(reference[i], to_rgba(canvas, decoded.colorspace));
        let mse: f64 = to_rgba(canvas, decoded.colorspace)
            .chunks_exact(4)
            .zip(source.chunks_exact(3))
            .flat_map(|(a, b)| (0..3).map(move |k| (f64::from(a[k]) - f64::from(b[k])).powi(2)))
            .sum::<f64>()
            / (w * h * 3) as f64;
        // about 36 dB; 255 colors over this gradient leave patches ~18 levels wide
        assert!(mse < 20.0, "frame {i}: mse {mse}");
    }
}

/// Pixels that turn transparent need the canvas cleared, which drawing over
/// cannot do: frames are stored whole and still decode exactly
#[test]
fn pixels_turning_transparent_round_trip() {
    let (w, h) = (20, 10);
    let frames: Vec<(Vec<u8>, u16)> = (0..6)
        .map(|f| {
            let mut data = vec![0_u8; w * h * 4];
            for y in 2..8 {
                for x in f * 2..f * 2 + 6 {
                    data[(y * w + x) * 4..][..4].copy_from_slice(&[200, 50 + f as u8 * 30, 10, 255]);
                }
            }
            (data, 5)
        })
        .collect();
    let encoded = encode(&frames, w, h, ColorSpace::RGBA, Some(0));
    let decoded = decode(&encoded);
    assert_eq!(decoded.colorspace, ColorSpace::RGBA);
    let reference = reference_rgba(&encoded);
    for (i, ((canvas, _), (source, _))) in decoded.frames.iter().zip(&frames).enumerate() {
        assert!(canvas == source, "frame {i}");
        assert!(reference[i] == *source, "frame {i}, gif crate");
    }
}

#[test]
fn grayscale_inputs() {
    let (w, h) = (16, 16);
    let luma: Vec<u8> = (0..w * h).map(|i| (i * 3) as u8).collect();
    let luma_alpha: Vec<u8> = (0..w * h).flat_map(|i| [(i * 5) as u8, if i % 3 == 0 { 0 } else { 255 }]).collect();
    for (data, colorspace) in [(luma, ColorSpace::Luma), (luma_alpha, ColorSpace::LumaA)] {
        let encoded = encode(&[(data.clone(), 0)], w, h, colorspace, None);
        let decoded = decode(&encoded);
        assert_eq!(to_rgba(&decoded.frames[0].0, decoded.colorspace), to_rgba(&data, colorspace));
    }
}

#[test]
fn loop_counts_follow_apng() {
    let frames: Vec<(Vec<u8>, u16)> = (0..3).map(|i| (vec![i * 50; 4 * 4 * 3], 10)).collect();
    for (plays, netscape) in [(0, Some(0_u16)), (1, None), (2, Some(1)), (70_000, Some(u16::MAX))] {
        let encoded = encode(&frames, 4, 4, ColorSpace::RGB, Some(plays));
        let mut decoder = GifDecoder::new(ZCursor::new(&encoded));
        decoder.decode_headers().unwrap();
        assert_eq!(decoder.loop_count(), netscape, "plays {plays}");
        let expected = if plays == 70_000 { u32::from(u16::MAX) + 1 } else { plays };
        assert_eq!(decoder.num_plays(), Some(expected));
    }
}

#[test]
fn rejects_bad_input() {
    let options = EncoderOptions::new(4, 4, ColorSpace::RGB, BitDepth::Eight);
    let data = vec![0; 4 * 4 * 3];
    let short = vec![0; 10];
    let mut e = GifEncoder::new(&data, options);
    e.add_frame(&short, 1);
    assert!(matches!(e.encode(&mut Vec::new()), Err(GifEncoderErrors::WrongBufferSize(48, 10))));

    let big = EncoderOptions::new(70_000, 1, ColorSpace::RGB, BitDepth::Eight);
    let data = vec![0; 70_000 * 3];
    assert!(matches!(
        GifEncoder::new(&data, big).encode(&mut Vec::new()),
        Err(GifEncoderErrors::InvalidDimensions(..))
    ));
    let cmyk = EncoderOptions::new(1, 1, ColorSpace::CMYK, BitDepth::Eight);
    assert!(matches!(
        GifEncoder::new(&[0; 4], cmyk).encode(&mut Vec::new()),
        Err(GifEncoderErrors::UnsupportedColorspace(_))
    ));
}
