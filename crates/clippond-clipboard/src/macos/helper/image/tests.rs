use super::*;
use objc2_core_foundation::CFRetained;
use objc2_core_graphics::{
    CGBitmapContextCreateImage, kCGColorSpaceDisplayP3, kCGColorSpaceGenericGrayGamma2_2,
    kCGColorSpaceSRGB,
};

fn decode(bytes: &[u8]) -> CFRetained<CGImage> {
    // SAFETY: as in `tiff_to_png`.
    unsafe {
        let source = CGImageSource::with_data(&CFData::from_bytes(bytes), None).unwrap();
        source.image_at_index(0, None).unwrap()
    }
}

fn profile(image: &CGImage) -> Option<String> {
    let space = CGImage::color_space(Some(image));
    CGColorSpace::name(space.as_deref()).map(|n| n.to_string())
}

/// As it looks on an ordinary screen, in 16 bits.
fn pixels(image: &CGImage) -> Vec<u16> {
    let (w, h) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    let mut out = vec![0u16; w * h * 4];
    // SAFETY: the context is as large as the buffer, which outlives it.
    unsafe {
        let space = CGColorSpace::with_name(Some(kCGColorSpaceSRGB)).unwrap();
        let kind = CGImageAlphaInfo::PremultipliedLast.0 | CGImageByteOrderInfo::Order16Host.0;
        let at = out.as_mut_ptr().cast();
        let page = CGBitmapContextCreate(at, w, h, 16, w * 8, Some(&space), kind);
        CGContext::draw_image(page.as_deref(), bounds(image), Some(image));
    }
    out
}

fn bounds(image: &CGImage) -> CGRect {
    let (w, h) = (CGImage::width(Some(image)), CGImage::height(Some(image)));
    CGRect {
        origin: CGPoint::ZERO,
        size: CGSize {
            width: w as f64,
            height: h as f64,
        },
    }
}

#[test]
fn the_largest_of_several_sizes_is_sent() {
    for sizes in [
        [(20, 10), (80, 40), (40, 20)],
        [(80, 40), (20, 10), (40, 20)],
    ] {
        let png = tiff_to_png(&sample_tiffs(&sizes)).unwrap();
        assert_eq!(crate::png_size(&png), Some((80, 40)), "{sizes:?}");
    }
}

#[test]
fn colours_survive() {
    let tiff = sample_tiff(300, 200);
    let png = tiff_to_png(&tiff).unwrap();
    assert_eq!(crate::png_size(&png), Some((300, 200)));
    let (before, after) = (decode(&tiff), decode(&png));
    assert_eq!(profile(&before).as_deref(), Some("kCGColorSpaceDisplayP3"));
    assert_eq!(profile(&after), profile(&before));
    assert!(
        pixels(&before) == pixels(&after),
        "the pixels are not the same"
    );
}

/// Every colour, and from left to right less transparent if it is at all.
fn drawn(space: &CFString, bits: usize, clear: bool) -> CFRetained<CGImage> {
    let (w, h, most) = (64, 64, (1u32 << bits) - 1);
    let space = CGColorSpace::with_name(Some(space)).unwrap();
    let grey = CGColorSpace::model(Some(&space)) == CGColorSpaceModel::Monochrome;
    let mut data = Vec::new();
    for i in 0..w * h {
        let (x, y) = ((i % w) as u32, (i / w) as u32);
        let alpha = if clear { most * x / 63 } else { most };
        let part = |n: u32| (alpha as u64 * n as u64 / 63) as u32;
        let pixel = [part(y), part(63 - y), part(y * x / 63), alpha];
        for v in if grey { &pixel[..1] } else { &pixel[..] } {
            match bits {
                8 => data.push(*v as u8),
                _ => data.extend((*v as u16).to_ne_bytes()),
            }
        }
    }
    let alpha = match (grey, clear) {
        (true, _) => CGImageAlphaInfo::None,
        (_, true) => CGImageAlphaInfo::PremultipliedLast,
        (_, false) => CGImageAlphaInfo::NoneSkipLast,
    };
    let order = if bits == 16 {
        CGImageByteOrderInfo::Order16Host.0
    } else {
        0
    };
    let (at, row) = (data.as_mut_ptr().cast(), data.len() / h);
    // SAFETY: the context is as large as the buffer, which outlives it.
    unsafe {
        let page = CGBitmapContextCreate(at, w, h, bits, row, Some(&space), alpha.0 | order);
        assert!(page.is_some());
        CGBitmapContextCreateImage(page.as_deref()).unwrap()
    }
}

fn tiff(image: &CGImage, more: &[(&CFString, f64)]) -> Vec<u8> {
    let (keys, values): (Vec<_>, Vec<_>) = more
        .iter()
        .map(|(k, v)| (*k, CFNumber::new_f64(*v)))
        .unzip();
    let values: Vec<&CFNumber> = values.iter().map(|v| &**v).collect();
    let more = CFDictionary::from_slices(&keys, &values);
    let kind = CFString::from_static_str(crate::macos::names::TIFF);
    // SAFETY: as in `tiff_to_png`, and all these properties are numbers.
    unsafe {
        let out = CFMutableData::new(None, 0).unwrap();
        let to = CGImageDestination::with_data(&out, &kind, 1, None).unwrap();
        to.add_image(image, Some(more.as_opaque()));
        assert!(to.finalize());
        out.to_vec()
    }
}

fn source(bytes: &[u8]) -> CFRetained<CGImageSource> {
    // SAFETY: as in `tiff_to_png`.
    unsafe { CGImageSource::with_data(&CFData::from_bytes(bytes), None).unwrap() }
}

fn property(bytes: &[u8], key: &CFString) -> Option<f64> {
    // SAFETY: as in `tiff_to_png`.
    unsafe {
        let about = source(bytes).properties_at_index(0, None).unwrap();
        let about = about.cast_unchecked::<CFString, CFType>();
        about.get(key)?.downcast::<CFNumber>().ok()?.as_f64()
    }
}

#[test]
fn the_quick_way_loses_nothing() {
    // SAFETY: these constants are always there.
    let (p3, srgb, dpi_x, dpi_y) = unsafe {
        let dpi = (kCGImagePropertyDPIWidth, kCGImagePropertyDPIHeight);
        (kCGColorSpaceDisplayP3, kCGColorSpaceSRGB, dpi.0, dpi.1)
    };
    for space in [p3, srgb] {
        for (bits, clear) in [(8, false), (8, true), (16, false), (16, true)] {
            let what = format!("{space}, {bits} bits, transparent: {clear}");
            let tiff = tiff(&drawn(space, bits, clear), &[(dpi_x, 144.0), (dpi_y, 72.0)]);
            let png = convert_quickly(&source(&tiff), 0).expect(&what);
            assert_eq!(tiff_to_png(&tiff).as_ref(), Some(&png));
            // Its depth, and whether it is RGB or RGBA.
            assert_eq!(
                png[24..26],
                [bits as u8, if clear { 6 } else { 2 }],
                "{what}"
            );
            let (before, after) = (decode(&tiff), decode(&png));
            assert_eq!(profile(&before), Some(space.to_string()));
            assert_eq!(profile(&after), profile(&before));
            let off = pixels(&before).into_iter().zip(pixels(&after));
            let off = off.map(|(a, b)| a.abs_diff(b)).max().unwrap();
            // PNG doesn't store colours multiplied by alpha, so they are
            // rounded. By half a step at most, which 8 bits don't show.
            let may = if !clear {
                0
            } else if bits == 8 {
                128
            } else {
                1
            };
            assert!(off <= may, "{what}: {off}");
            for (key, dpi) in [(dpi_x, 144.0), (dpi_y, 72.0)] {
                let got = property(&png, key).unwrap();
                assert!((got - dpi).abs() < 0.1, "{what}: {got} dpi");
            }
        }
    }
}

#[test]
fn pictures_do_not_grow_much_for_speed() {
    // Like a page of text, the same rows of fine specks over and over.
    let (w, h) = (1200, 800);
    let ink = crate::conformance::noise(40 * w, 1);
    let mut data = Vec::new();
    for i in 0..w * h {
        let (x, y) = (i % w, i / w);
        let n = ink[y % 40 * w + x];
        data.extend(
            [if y % 40 > 12 || n > 80 {
                255
            } else {
                n / 20 * 50
            }; 4],
        );
    }
    let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).unwrap();
    // SAFETY: the context is as large as the buffer, which outlives it.
    let page = unsafe {
        let (at, kind) = (data.as_mut_ptr().cast(), CGImageAlphaInfo::NoneSkipLast.0);
        let page = CGBitmapContextCreate(at, w, h, 8, w * 4, Some(&space), kind);
        CGBitmapContextCreateImage(page.as_deref()).unwrap()
    };
    for (what, tiff) in [
        ("text", tiff(&page, &[])),
        ("a photo", sample_tiff(1200, 800)),
    ] {
        let ours = convert_quickly(&source(&tiff), 0).unwrap().len();
        let theirs = convert_by_system(&source(&tiff), 0).unwrap().len();
        println!("{what}: {ours} bytes, and {theirs} by the system");
        assert!(
            ours < theirs * 3 / 2,
            "{what}: {ours} bytes instead of {theirs}"
        );
    }
}

#[test]
fn what_is_rare_is_left_to_the_system() {
    // SAFETY: these constants are always there.
    let (grey, srgb, turned) = unsafe {
        (
            kCGColorSpaceGenericGrayGamma2_2,
            kCGColorSpaceSRGB,
            kCGImagePropertyOrientation,
        )
    };
    let colour = drawn(srgb, 8, false);
    for (tiff, turn) in [
        (tiff(&drawn(grey, 8, false), &[]), 1.0),
        (tiff(&colour, &[(turned, 6.0)]), 6.0),
    ] {
        assert!(convert_quickly(&source(&tiff), 0).is_none(), "{turn}");
        let png = tiff_to_png(&tiff).unwrap();
        assert_eq!(property(&png, turned).unwrap_or(1.0), turn);
        assert!(pixels(&decode(&tiff)) == pixels(&decode(&png)), "{turn}");
    }
}

#[test]
fn broken_and_enormous_images_are_refused() {
    let tiff = sample_tiff(30, 20);
    assert!(tiff_to_png(&tiff[..100]).is_none());
    assert!(tiff_to_png(b"").is_none());
    // Its first tags are the width and the height.
    let mut huge = tiff.clone();
    let little = &huge[..2] == b"II";
    let u16_at = |b: &[u8], i: usize| {
        let two = [b[i], b[i + 1]];
        if little {
            u16::from_le_bytes(two)
        } else {
            u16::from_be_bytes(two)
        }
    };
    let four: [u8; 4] = huge[4..8].try_into().unwrap();
    let at = if little {
        u32::from_le_bytes(four)
    } else {
        u32::from_be_bytes(four)
    } as usize;
    let mut changed = 0;
    for i in 0..u16_at(&huge, at) as usize {
        let entry = at + 2 + i * 12;
        if matches!(u16_at(&huge, entry), 256 | 257) {
            // As a 32-bit number, whatever it was.
            let (kind, value) = (4u16, 60_000u32);
            if little {
                huge[entry + 2..entry + 4].copy_from_slice(&kind.to_le_bytes());
                huge[entry + 8..entry + 12].copy_from_slice(&value.to_le_bytes());
            } else {
                huge[entry + 2..entry + 4].copy_from_slice(&kind.to_be_bytes());
                huge[entry + 8..entry + 12].copy_from_slice(&value.to_be_bytes());
            }
            changed += 1;
        }
    }
    assert_eq!(changed, 2);
    assert!(tiff_to_png(&huge).is_none());
}
