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
        convert_quickly(&source, largest).or_else(|| convert_by_system(&source, largest))
    }
}

fn convert_by_system(source: &CGImageSource, index: usize) -> Option<Vec<u8>> {
    // SAFETY: as in `tiff_to_png`.
    unsafe {
        let out = CFMutableData::new(None, 0)?;
        let kind = CFString::from_static_str(crate::macos::names::PNG);
        let to = CGImageDestination::with_data(&out, &kind, 1, None)?;
        to.add_image_from_source(source, index, None::<&CFDictionary>);
        to.finalize().then(|| out.to_vec())
    }
}

/// The system squeezes a PNG for several times as long, to save little. None for
/// what is rare, which is left to it: anything but RGB in 8 or 16 bits, pictures
/// that lie on their side, and transparent ones whose colours would be rounded.
fn convert_quickly(source: &CGImageSource, index: usize) -> Option<Vec<u8>> {
    use CGImageAlphaInfo as Alpha;
    // SAFETY: as in `tiff_to_png`.
    let about = unsafe { source.properties_at_index(index, None)? };
    // SAFETY: as in `tiff_to_png`.
    let about = unsafe { about.cast_unchecked::<CFString, CFType>() };
    let number = |key| about.get(key)?.downcast::<CFNumber>().ok()?.as_f64();
    // SAFETY: the system's constants are always there.
    let (turned, dpi_x, dpi_y) = unsafe {
        (
            number(kCGImagePropertyOrientation),
            number(kCGImagePropertyDPIWidth),
            number(kCGImagePropertyDPIHeight),
        )
    };
    if turned.is_some_and(|o| o != 1.0) {
        return None;
    }
    // SAFETY: as in `tiff_to_png`.
    let image = unsafe { source.image_at_index(index, None)? };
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
    let alpha = CGImage::alpha_info(image);
    let solid = matches!(
        alpha,
        Alpha::None | Alpha::NoneSkipFirst | Alpha::NoneSkipLast
    );
    let mut data = draw(image, &space, bytes, solid)?;
    let opaque = solid
        || match bytes {
            1 => divide_by_alpha::<1>(&mut data),
            _ => divide_by_alpha::<2>(&mut data),
        };
    if !opaque && !matches!(alpha, Alpha::PremultipliedFirst | Alpha::PremultipliedLast) {
        return None;
    }
    if opaque {
        remove_alpha(&mut data, bytes);
    }

    let mut info =
        png::Info::with_size(CGImage::width(image) as u32, CGImage::height(image) as u32);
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
    info.pixel_dims = pixel_dims(dpi_x, dpi_y);
    // Fine for photos, which hardly get smaller anyway. But it can't pack what
    // repeats, so a screenshot would be four times as large as it has to be.
    let quick = pack(info.clone(), &data, DeflateCompression::FdeflateUltraFast)?;
    if quick.len() > data.len() / 5 * 2 {
        return Some(quick);
    }
    pack(info, &data, DeflateCompression::Level(2))
}

/// The pixels as red, green, blue and alpha, in the order of a PNG whatever it
/// was before. Each number has that many bytes.
fn draw(
    image: Option<&CGImage>,
    space: &CGColorSpace,
    bytes: usize,
    solid: bool,
) -> Option<Vec<u8>> {
    let (w, h) = (CGImage::width(image), CGImage::height(image));
    let mut data = vec![0u8; w * h * 4 * bytes];
    let kind = if solid {
        CGImageAlphaInfo::NoneSkipLast
    } else {
        CGImageAlphaInfo::PremultipliedLast
    };
    let order = if bytes == 2 {
        CGImageByteOrderInfo::Order16Big.0
    } else {
        0
    };
    let (at, row) = (data.as_mut_ptr().cast(), w * 4 * bytes);
    // SAFETY: the page is as large as the buffer, which outlives it.
    let page =
        unsafe { CGBitmapContextCreate(at, w, h, 8 * bytes, row, Some(space), kind.0 | order)? };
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
    Some(data)
}

/// Leaves only the colours, for a picture without a transparent pixel.
fn remove_alpha(data: &mut Vec<u8>, bytes: usize) {
    let pixels = data.len() / (4 * bytes);
    for i in 0..pixels {
        data.copy_within(i * 4 * bytes..(i * 4 + 3) * bytes, i * 3 * bytes);
    }
    data.truncate(pixels * 3 * bytes);
}

/// It decides how large a screenshot is when pasted into a document.
fn pixel_dims(dpi_x: Option<f64>, dpi_y: Option<f64>) -> Option<png::PixelDimensions> {
    let per_metre = |dpi: f64| Some((dpi / 0.0254).round() as u32).filter(|n| *n > 0);
    Some(png::PixelDimensions {
        xppu: per_metre(dpi_x?)?,
        yppu: per_metre(dpi_y?)?,
        unit: png::Unit::Meter,
    })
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
    let kind = CFString::from_static_str(crate::macos::names::TIFF);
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
mod tests;
