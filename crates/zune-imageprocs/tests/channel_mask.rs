//! Channel masks (ImageMagick's `-channel`): only the selected channels change.
use zune_core::bit_depth::BitDepth;
use zune_core::colorspace::ColorSpace;
use zune_image::channel_mask::ChannelMask;
use zune_image::errors::ImageErrors;
use zune_image::image::Image;
use zune_imageprocs::composite::CompositeMethod;
use zune_imageprocs::flip::FlipDirection;
use zune_imageprocs::mirror::MirrorMode;
use zune_imageprocs::resize::{ResizeDimensions, ResizeMethod};
use zune_image::metadata::AlphaState;
use zune_imageprocs::transfer_curve::{ConversionType, TransferFunction};
use zune_imageprocs::spatial_ops::SpatialOperations;
use zune_imageprocs::threshold::ThresholdMethod;
use zune_imageprocs::FilterExt;

type Filter = (&'static str, Box<dyn Fn(Image) -> Result<Image, ImageErrors>>);

fn pattern(cs: ColorSpace, depth: BitDepth) -> Image {
    let mut img = Image::from_fn::<u8, _>(23, 17, cs, |y, x, p| {
        for (i, v) in p.iter_mut().enumerate() {
            *v = ((x * 37 + y * 11 + i * 50) % 256) as u8;
        }
    });
    img.convert_depth(depth).unwrap();
    img
}

fn channel_bytes(img: &Image) -> Vec<zune_image::channel::Channel> {
    img.frames_ref()[0]
        .channels_ref(img.colorspace(), false)
        .to_vec()
}

/// Filters that keep the image's shape: masks apply to them.
fn filters() -> Vec<Filter> {
    vec![
        // per-channel, honour the mask natively
        ("invert", Box::new(|i: Image| i.invert())),
        ("brighten", Box::new(|i: Image| i.brighten(0.2))),
        ("contrast", Box::new(|i: Image| i.contrast(30.0))),
        ("exposure", Box::new(|i: Image| i.exposure(1.5, 0.0))),
        ("gamma", Box::new(|i: Image| i.gamma(2.2))),
        ("stretch_contrast", Box::new(|i: Image| {
            let max = f32::from(i.depth().max_value());
            i.stretch_contrast(0.2 * max, 0.8 * max)
        })),
        ("threshold", Box::new(|i: Image| i.threshold(100.0, ThresholdMethod::Binary))),
        ("box_blur", Box::new(|i: Image| i.box_blur(5))),
        ("gaussian_blur", Box::new(|i: Image| i.gaussian_blur(2.0))),
        ("median_blur", Box::new(|i: Image| i.median_blur(2))),
        ("bilateral_filter", Box::new(|i: Image| i.bilateral_filter(5, 25.0, 25.0))),
        ("sharpen", Box::new(|i: Image| i.sharpen(1.5, 0, 80))),
        ("convolve", Box::new(|i: Image| i.convolve(vec![1.0 / 9.0; 9], 1.0))),
        ("spatial", Box::new(|i: Image| i.spatial(2, SpatialOperations::Maximum))),
        ("sobel", Box::new(|i: Image| i.sobel())),
        ("scharr", Box::new(|i: Image| i.scharr())),
        // cross-channel, emulated
        ("hsv_adjust", Box::new(|i: Image| i.hsv_adjust(40.0, 1.3, 1.0))),
        ("color_matrix", Box::new(|i: Image| {
            i.color_matrix([
                [0.3, 0.6, 0.1, 0.0, 0.0],
                [0.3, 0.6, 0.1, 0.0, 0.0],
                [0.3, 0.6, 0.1, 0.0, 0.0],
                [0.0, 0.0, 0.0, 1.0, 0.0],
            ])
        })),
        #[cfg(feature = "fx")]
        ("fx", Box::new(|i: Image| i.fx("u * 0.5 + r * 0.25"))),
        // two images: the second one is unmasked
        ("blend", Box::new(|i: Image| {
            let other = unmasked(&i).invert()?;
            i.blend(&other, 0.3)
        })),
        ("composite", Box::new(|i: Image| {
            let other = unmasked(&i).invert()?.crop(9, 7, 2, 3)?;
            i.composite(&other, CompositeMethod::Over, (4, 5))
        })),
    ]
}

/// A copy of `image` without its channel mask.
fn unmasked(image: &Image) -> Image {
    let mut copy = image.clone();
    copy.set_channel_mask(ChannelMask::ALL);
    copy
}

/// Every channel, named explicitly, so filters that normally skip alpha change it too.
fn every_channel() -> ChannelMask {
    ChannelMask::COLOR.union(ChannelMask::ALPHA)
}

#[test]
fn masked_filters_change_only_selected_channels() {
    let masks = [
        ("R", ChannelMask::RED),
        ("GB", ChannelMask::GREEN.union(ChannelMask::BLUE)),
        ("A", ChannelMask::ALPHA),
        ("RGB", ChannelMask::RGB),
        ("none", ChannelMask::NONE),
    ];
    let mut failures = vec![];
    for (name, filter) in filters() {
        for cs in [ColorSpace::RGB, ColorSpace::RGBA, ColorSpace::BGRA, ColorSpace::LumaA] {
            for depth in [BitDepth::Eight, BitDepth::Sixteen, BitDepth::Float32] {
                let original = pattern(cs, depth);
                // the filter on every channel, alpha included, for comparison
                let mut all = original.clone();
                all.set_channel_mask(every_channel());
                let Ok(full) = filter(all) else {
                    continue; // unsupported depth or colorspace
                };
                let full = channel_bytes(&full);
                let before = channel_bytes(&original);

                for (mask_name, mask) in masks {
                    let mut img = original.clone();
                    img.set_channel_mask(mask);
                    let out = match filter(img) {
                        Ok(out) => out,
                        Err(e) => {
                            failures.push(format!("{name} {cs:?} {depth:?} -channel {mask_name}: {e:?}"));
                            continue;
                        }
                    };
                    if out.channel_mask() != mask {
                        failures.push(format!("{name}: mask not kept"));
                    }
                    for (i, after) in channel_bytes(&out).iter().enumerate() {
                        let selected = mask.selects_index(cs, i);
                        let expected = if selected { &full[i] } else { &before[i] };
                        if after != expected {
                            failures.push(format!(
                                "{name} {cs:?} {depth:?} -channel {mask_name}: channel {i} ({}) wrong",
                                if selected { "selected, differs from unmasked result" } else { "not selected, but changed" }
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn red_means_red_in_any_layout() {
    for (cs, red_index) in [(ColorSpace::RGB, 0), (ColorSpace::BGR, 2), (ColorSpace::ARGB, 1)] {
        let mut img = pattern(cs, BitDepth::Eight);
        let before = channel_bytes(&img);
        img.set_channel_mask(ChannelMask::RED);
        let after = channel_bytes(&img.invert().unwrap());
        for i in 0..before.len() {
            assert_eq!(after[i] != before[i], i == red_index, "{cs:?} channel {i}");
        }
    }
}

#[test]
fn shape_changing_filters_ignore_the_mask() {
    let mut img = pattern(ColorSpace::RGB, BitDepth::Eight);
    img.set_channel_mask(ChannelMask::RED);
    let out = img
        .resize(ResizeDimensions::Exact(10, 8), ResizeMethod::Bilinear)
        .unwrap()
        .rotate(90.0, 0.0)
        .unwrap();
    assert_eq!(out.dimensions(), (8, 10));
    assert_eq!(out.channel_mask(), ChannelMask::RED);
}

#[test]
fn mask_persists_until_reset() {
    let mut img = pattern(ColorSpace::RGB, BitDepth::Eight);
    let before = channel_bytes(&img);
    assert_eq!(img.set_channel_mask(ChannelMask::RED), ChannelMask::ALL);
    let mut img = img.invert().unwrap().invert().unwrap().invert().unwrap();
    let after = channel_bytes(&img);
    assert_ne!(after[0], before[0]);
    assert_eq!(after[1..], before[1..]);

    // like `+channel`
    assert_eq!(img.set_channel_mask(ChannelMask::ALL), ChannelMask::RED);
    let after = channel_bytes(&img.invert().unwrap());
    assert_eq!(after[0], before[0]);
    assert_ne!(after[1], before[1]);
}

#[test]
fn geometry_and_reencoding_ignore_the_mask() {
    // these move or re-encode whole pixels: under any mask they must give the
    // same result as without one
    let filters: Vec<Filter> = vec![
        ("flip", Box::new(|i: Image| i.flip(FlipDirection::Vertical))),
        ("mirror", Box::new(|i: Image| i.mirror(MirrorMode::East))),
        ("rotate 180", Box::new(|i: Image| i.rotate(180.0, 0.0))),
        ("rotate 30", Box::new(|i: Image| i.rotate(30.0, 0.0))),
        ("transpose", Box::new(|i: Image| i.transpose())),
        ("crop", Box::new(|i: Image| i.crop(10, 8, 3, 2))),
        ("premultiply", Box::new(|i: Image| i.premultiply_alpha(AlphaState::PreMultiplied))),
        ("transfer curve", Box::new(|i: Image| {
            i.transfer_curve(TransferFunction::Srgb, ConversionType::GammaToLinear)
        })),
    ];
    for (name, filter) in filters {
        for cs in [ColorSpace::RGB, ColorSpace::RGBA] {
            let expected = channel_bytes(&filter(pattern(cs, BitDepth::Eight)).unwrap());
            for mask in [ChannelMask::RED, ChannelMask::ALPHA, ChannelMask::NONE] {
                let mut img = pattern(cs, BitDepth::Eight);
                img.set_channel_mask(mask);
                let out = filter(img).unwrap();
                assert_eq!(channel_bytes(&out), expected, "{name} {cs:?} {mask:?}");
                assert_eq!(out.channel_mask(), mask, "{name}: mask not kept");
            }
        }
    }
}

#[test]
fn explicit_alpha_mask_reaches_filters_that_skip_alpha() {
    // like `magick in.png -channel A -negate`
    let original = pattern(ColorSpace::RGBA, BitDepth::Eight);
    let before = channel_bytes(&original);

    let out = original.clone().invert().unwrap();
    assert_eq!(channel_bytes(&out)[3], before[3], "alpha is left alone by default");

    let mut img = original.clone();
    img.set_channel_mask(ChannelMask::ALPHA);
    let after = channel_bytes(&img.invert().unwrap());
    assert_eq!(after[..3], before[..3]);
    let alpha = after[3].reinterpret_as::<u8>().unwrap();
    let old = before[3].reinterpret_as::<u8>().unwrap();
    assert!(alpha.iter().zip(old).all(|(a, o)| *a == 255 - o));
}

#[cfg(feature = "fx")]
#[test]
fn fx_writes_only_masked_channels_but_reads_all() {
    // like `magick in.png -channel A -fx "i/w"`: alpha becomes a horizontal ramp
    let mut img = pattern(ColorSpace::RGBA, BitDepth::Eight);
    let before = channel_bytes(&img);
    img.set_channel_mask(ChannelMask::ALPHA);
    let out = img.fx("i / w").unwrap();
    let after = channel_bytes(&out);
    assert_eq!(after[..3], before[..3]);
    let alpha = after[3].reinterpret_as::<u8>().unwrap();
    let w = out.dimensions().0;
    for (x, a) in alpha.iter().take(w).enumerate() {
        assert_eq!(*a, ((x as f64 / w as f64) * 255.0).round() as u8);
    }

    // `-channel R -fx g`: red takes green's value, nothing else changes
    let mut img = pattern(ColorSpace::RGB, BitDepth::Eight);
    let before = channel_bytes(&img);
    img.set_channel_mask(ChannelMask::RED);
    let after = channel_bytes(&img.fx("g").unwrap());
    assert_eq!(after[0], before[1]);
    assert_eq!(after[1..], before[1..]);
}

#[test]
fn hald_clut_honours_the_targets_mask() {
    use zune_image::traits::OperationsTrait;
    use zune_imageprocs::hald_clut::HaldClut;

    // a level-4 Hald CLUT (64x64) that inverts every colour
    let level = 4;
    let n = level * level;
    let side = level * level * level;
    let clut = Image::from_fn::<u8, _>(side, side, ColorSpace::RGB, |y, x, p| {
        let i = y * side + x;
        let scale = |v: usize| 255 - (v * 255 / (n - 1)) as u8;
        p[0] = scale(i % n);
        p[1] = scale((i / n) % n);
        p[2] = scale(i / (n * n));
    });

    let original = pattern(ColorSpace::RGB, BitDepth::Eight);
    let before = channel_bytes(&original);

    let mut target = original.clone();
    target.set_channel_mask(ChannelMask::RED);
    let mut stack = vec![target, clut.clone()];
    HaldClut::new().execute_multiple(&mut stack).unwrap();
    let after = channel_bytes(&stack[0]);
    assert_eq!(after[1..], before[1..], "green and blue are kept");

    // red is (about) inverted
    let red = after[0].reinterpret_as::<u8>().unwrap();
    let old = before[0].reinterpret_as::<u8>().unwrap();
    assert!(red.iter().zip(old).all(|(r, o)| (i32::from(*r) - (255 - i32::from(*o))).abs() <= 2));
}
