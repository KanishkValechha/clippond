//! TIFF to PNG. Some apps offer nothing but TIFF, and macOS doesn't convert it.

use crate::image_is_reasonable;
use objc2_core_foundation::{
    CFData, CFDictionary, CFMutableData, CFNumber, CFString, CFType, CGPoint, CGRect, CGSize,
};
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBlendMode, CGColorSpace, CGColorSpaceModel, CGContext, CGImage,
    CGImageAlphaInfo, CGImageByteOrderInfo, CGImageComponentInfo,
};
use objc2_image_io::{
    CGImageDestination, CGImageSource, kCGImagePropertyDPIHeight, kCGImagePropertyDPIWidth,
    kCGImagePropertyOrientation, kCGImagePropertyPixelHeight, kCGImagePropertyPixelWidth,
};
use png::DeflateCompression;

/// The same picture with the same colour profile. A TIFF can hold it in several
/// sizes, and the largest is the one to send. None if there is none that can be
/// read, or it would unpack to more than anybody should have to hold.
pub fn tiff_to_png(tiff: &[u8]) -> Option<Vec<u8>> {
    let data = CFData::from_bytes(tiff);
    // SAFETY: no options are given, and the system documents what the
    // properties are. `None` stands for the default allocator.
    unsafe {
        let source = CGImageSource::with_data(&data, None)?;
        let pixels = |i: usize| {
            let about = source.properties_at_index(i, None)?;
            let about = about.cast_unchecked::<CFString, CFType>();
            let side = |key| {
                about
                    .get(key)?
                    .downcast::<CFNumber>()
                    .ok()?
                    .as_i64()?
                    .try_into()
                    .ok()
            };
            let (w, h): (u32, u32) = (
                side(kCGImagePropertyPixelWidth)?,
                side(kCGImagePropertyPixelHeight)?,
            );
            image_is_reasonable(w, h).then_some(u64::from(w) * u64::from(h))
        };
        // The first of those that are equally large.
        let largest = (0..source.count()).rev().max_by_key(|&i| pixels(i))?;
        pixels(largest)?;
        quickly(&source, largest).or_else(|| by_the_system(&source, largest))
    }
}

fn by_the_system(source: &CGImageSource, index: usize) -> Option<Vec<u8>> {
    // SAFETY: as in `tiff_to_png`.
    unsafe {
        let out = CFMutableData::new(None, 0)?;
        let kind = CFString::from_static_str(super::names::PNG);
        let to = CGImageDestination::with_data(&out, &kind, 1, None)?;
        to.add_image_from_source(source, index, None::<&CFDictionary>);
        to.finalize().then(|| out.to_vec())
    }
}

/// The system squeezes a PNG for several times as long, to save little. None for
/// what is rare, which is left to it: anything but RGB in 8 or 16 bits, pictures
/// that lie on their side, and transparent ones whose colours would be rounded.
fn quickly(source: &CGImageSource, index: usize) -> Option<Vec<u8>> {
    // SAFETY: as in `tiff_to_png`. The page is as large as the buffer, which
    // outlives it.
    unsafe {
        let about = source.properties_at_index(index, None)?;
        let about = about.cast_unchecked::<CFString, CFType>();
        let number = |key| about.get(key)?.downcast::<CFNumber>().ok()?.as_f64();
        if number(kCGImagePropertyOrientation).is_some_and(|o| o != 1.0) {
            return None;
        }
        let image = source.image_at_index(index, None)?;
        let image = Some(&*image);
        let bytes = match CGImage::bits_per_component(image) {
            8 => 1,
            16 => 2,
            _ => return None,
        };
        let space = CGImage::color_space(image)?;
        if CGColorSpace::model(Some(&space)) != CGColorSpaceModel::RGB
            || CGImage::bitmap_info(image).0 & CGImageComponentInfo::Float.0 != 0
        {
            return None;
        }
        let profile = CGColorSpace::icc_data(Some(&space))?.to_vec();
        use CGImageAlphaInfo as Alpha;
        let alpha = CGImage::alpha_info(image);
        let solid = matches!(
            alpha,
            Alpha::None | Alpha::NoneSkipFirst | Alpha::NoneSkipLast
        );
        let (w, h) = (CGImage::width(image), CGImage::height(image));

        // Whatever the order of its bytes was, this brings them into that of PNG.
        let mut data = vec![0u8; w * h * 4 * bytes];
        let kind = if solid {
            Alpha::NoneSkipLast
        } else {
            Alpha::PremultipliedLast
        };
        let order = if bytes == 2 {
            CGImageByteOrderInfo::Order16Big.0
        } else {
            0
        };
        let (at, row) = (data.as_mut_ptr().cast(), w * 4 * bytes);
        let page = CGBitmapContextCreate(at, w, h, 8 * bytes, row, Some(&space), kind.0 | order)?;
        CGContext::set_blend_mode(Some(&page), CGBlendMode::Copy);
        let size = CGSize {
            width: w as f64,
            height: h as f64,
        };
        CGContext::draw_image(
            Some(&page),
            CGRect {
                origin: CGPoint::ZERO,
                size,
            },
            image,
        );
        drop(page);

        let opaque = solid
            || match bytes {
                1 => divide_by_alpha::<1>(&mut data),
                _ => divide_by_alpha::<2>(&mut data),
            };
        if !opaque && !matches!(alpha, Alpha::PremultipliedFirst | Alpha::PremultipliedLast) {
            return None;
        }
        if opaque {
            for i in 0..w * h {
                data.copy_within(i * 4 * bytes..(i * 4 + 3) * bytes, i * 3 * bytes);
            }
            data.truncate(w * h * 3 * bytes);
        }

        let mut info = png::Info::with_size(w as u32, h as u32);
        info.color_type = if opaque {
            png::ColorType::Rgb
        } else {
            png::ColorType::Rgba
        };
        info.bit_depth = if bytes == 2 {
            png::BitDepth::Sixteen
        } else {
            png::BitDepth::Eight
        };
        info.icc_profile = Some(profile.into());
        let per_metre = |key| Some((number(key)? / 0.0254).round() as u32).filter(|n| *n > 0);
        // It decides how large a screenshot is when pasted into a document.
        if let Some((xppu, yppu)) =
            per_metre(kCGImagePropertyDPIWidth).zip(per_metre(kCGImagePropertyDPIHeight))
        {
            info.pixel_dims = Some(png::PixelDimensions {
                xppu,
                yppu,
                unit: png::Unit::Meter,
            });
        }
        // Fine for photos, which hardly get smaller anyway. But it can't pack what
        // repeats, so a screenshot would be four times as large as it has to be.
        let quick = pack(info.clone(), &data, DeflateCompression::FdeflateUltraFast)?;
        if quick.len() > data.len() / 5 * 2 {
            return Some(quick);
        }
        pack(info, &data, DeflateCompression::Level(2))
    }
}

fn pack(info: png::Info, data: &[u8], how: DeflateCompression) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut to = png::Encoder::with_info(&mut out, info).ok()?;
    to.set_deflate_compression(how);
    to.write_header().ok()?.write_image_data(data).ok()?;
    Some(out)
}

/// A PNG holds the full colour of a pixel that is half transparent, and a page
/// only half of it. True if no pixel is transparent. Numbers have `N` bytes.
fn divide_by_alpha<const N: usize>(data: &mut [u8]) -> bool {
    let number = |b: &[u8]| b.iter().fold(0, |n, b| n << 8 | u64::from(*b));
    let most = (1 << (8 * N)) - 1;
    let mut opaque = true;
    for pixel in data.chunks_exact_mut(4 * N) {
        let (colours, alpha) = pixel.split_at_mut(3 * N);
        let a = number(alpha);
        if a == most {
            continue;
        }
        opaque = false;
        for c in colours.as_chunks_mut::<N>().0.iter_mut().filter(|_| a > 0) {
            let n = ((number(c) * most + a / 2) / a).min(most);
            c.copy_from_slice(&n.to_be_bytes()[8 - N..]);
        }
    }
    opaque
}

/// Something like a photo, in the colours of a modern Mac's screen.
#[cfg(feature = "testing")]
pub fn sample_tiff(width: usize, height: usize) -> Vec<u8> {
    sample_tiffs(&[(width, height)])
}

/// The same picture in several sizes, in one file.
#[cfg(feature = "testing")]
pub fn sample_tiffs(sizes: &[(usize, usize)]) -> Vec<u8> {
    let kind = CFString::from_static_str(super::names::TIFF);
    // SAFETY: as in `tiff_to_png`.
    unsafe {
        let out = CFMutableData::new(None, 0).unwrap();
        let to = CGImageDestination::with_data(&out, &kind, sizes.len(), None).unwrap();
        for &(w, h) in sizes {
            to.add_image(&sample(w, h), None);
        }
        assert!(to.finalize());
        out.to_vec()
    }
}

#[cfg(feature = "testing")]
fn sample(width: usize, height: usize) -> objc2_core_foundation::CFRetained<CGImage> {
    use objc2_core_graphics::{CGBitmapContextCreateImage, kCGColorSpaceDisplayP3};
    let mut pixels = Vec::with_capacity(width * height * 4);
    let grain = crate::conformance::noise(width * height, 1);
    for (i, n) in grain.into_iter().enumerate() {
        let (x, y) = (i % width * 255 / width, i / width * 255 / height);
        let soft = |v: usize| (v as u8).saturating_add(n % 8);
        pixels.extend([soft(x), soft(y), soft(255 - x), 255]);
    }
    // SAFETY: the context is as large as the buffer, which outlives it, and the
    // rest is as in `tiff_to_png`.
    unsafe {
        let p3 = CGColorSpace::with_name(Some(kCGColorSpaceDisplayP3)).unwrap();
        let at = pixels.as_mut_ptr().cast();
        let alpha = CGImageAlphaInfo::PremultipliedLast.0;
        let page = CGBitmapContextCreate(at, width, height, 8, width * 4, Some(&p3), alpha);
        CGBitmapContextCreateImage(page.as_deref()).unwrap()
    }
}

#[cfg(all(test, feature = "testing"))]
mod tests {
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
        let kind = CFString::from_static_str(super::super::names::TIFF);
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
                let png = quickly(&source(&tiff), 0).expect(&what);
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
            let ours = quickly(&source(&tiff), 0).unwrap().len();
            let theirs = by_the_system(&source(&tiff), 0).unwrap().len();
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
            assert!(quickly(&source(&tiff), 0).is_none(), "{turn}");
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
}
