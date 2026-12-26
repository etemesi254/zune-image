use zune_core::bytestream::ZCursor;
use zune_core::colorspace::ColorSpace;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

fn lossless_image(sof: u8, components: u8, include_dqt: bool) -> Vec<u8> {
    let mut data = vec![0xff, 0xd8];
    if include_dqt {
        data.extend([0xff, 0xdb, 0, 67, 0]);
        data.extend([1; 64]);
    }
    data.extend([0xff, sof, 0, 8 + 3 * components, 8, 0, 1, 0, 1, components]);
    for id in 1..=components {
        data.extend([id, 0x11, 0]);
    }
    if sof == 0xc3 {
        data.extend([0xff, 0xc4, 0, 20, 0, 1]);
        data.extend([0; 15]);
        data.push(0);
    }
    data.extend([0xff, 0xda, 0, 6 + 2 * components, components]);
    for id in 1..=components {
        data.extend([id, 0]);
    }
    data.extend([1, 0, 0]);
    if sof == 0xc3 {
        // One zero-difference Huffman code per component, then one-bit padding.
        data.push((1 << (8 - components)) - 1);
    } else {
        // QM interval encoding one or three zero differences using DC table 0.
        data.extend([0x80, 0]);
    }
    data.extend([0xff, 0xd9]);
    data
}

fn check_lossless_raw_metadata(sof: u8) {
    for components in [1, 3] {
        for include_dqt in [false, true] {
            let data = lossless_image(sof, components, include_dqt);
            // No marker describes these frames, so three components are RGB.
            let color = if components == 1 { ColorSpace::Luma } else { ColorSpace::RGB };
            let options = DecoderOptions::default()
                .set_strict_mode(true)
                .jpeg_set_out_colorspace(color);
            let mut decoder = JpegDecoder::new_with_options(ZCursor::new(&data), options);
            decoder.decode_headers().unwrap();
            {
                let mut raw = decoder.raw_output();
                assert_eq!(raw.num_components(), None);
                assert_eq!(raw.component_ids(), None);
                assert_eq!(raw.quantization_tables(), None);
                let mut planes = vec![vec![0xa5; 64]; usize::from(components)];
                let mut refs: Vec<_> = planes.iter_mut().map(Vec::as_mut_slice).collect();
                assert!(raw.decode_into_planes(&mut refs).is_err());
                assert!(planes.iter().flatten().all(|&sample| sample == 0xa5));
            }
            let expected = vec![128; usize::from(components)];
            assert_eq!(decoder.decode().unwrap(), expected);
            assert_eq!(decoder.raw_output().quantization_tables(), None);
            let mut decoder = JpegDecoder::new_with_options(ZCursor::new(&data), options);
            let mut output = vec![0xa5; expected.len()];
            decoder.decode_into(&mut output).unwrap();
            assert_eq!(output, expected);
        }
    }
}

#[test]
fn huffman_lossless_does_not_advertise_raw_output() {
    check_lossless_raw_metadata(0xc3);
}

#[cfg(feature = "arith")]
#[test]
fn arithmetic_lossless_does_not_advertise_raw_output() {
    check_lossless_raw_metadata(0xcb);
}
